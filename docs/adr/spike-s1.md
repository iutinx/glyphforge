# Spike S1 — does glyphize look good?

The risk spike of architecture.md §18. The question:

> Does glyphize look good (reference-quality) from 2.5D layers?

**Status: in progress.** The slices S1a, S1b and S1c are done; the shape
matching (S1d), the tuning and the verdict (S1e), and the camera against the
shimmer (S8) are not.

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

## Still to come

- **S1d** — mode C, the shape matching, against the descriptors the baker
  already baked (`desc_*.bin`: the coverage grid, the mean and the
  orientation of every glyph).
- **S1e** — the tuning, and the verdict: the author judges the pictures, and
  the ADR records the mode, the settings and the look decisions.
- **S8** — the camera against the shimmer, in the same spike (§7.5, §9.6):
  `CameraSnap::None`, `ToCell` and the hybrid, and the default that is chosen.
- **Open questions this spike has to answer:** the format of the normal
  (architecture.md §8.3 leaves it open), the supersample factor (O17 says 2),
  and the default camera snap (O16).
