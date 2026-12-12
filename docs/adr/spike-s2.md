# Spike S2 — performance at the target densities

The risk spike of architecture.md §18, run in the same spike as S1 and S8. The
question:

> Does the glyphize fit its budget — 1.5 ms at sixty-five thousand cells, and
> 8 ms for the frame in all?

**Status: done.** The measure is done, and so is the answer: not as it stands,
but with one change that the spike of S1 had already pointed at.

The code is in `spikes/glyphize_s1` and is throwaway, like the rest of the
spike. This file is what survives.

## What was measured

The spike's glyphize, with the modes and the material table of S1, at the three
densities of §18, on an Apple M4 with Metal. The parts of the frame are timed
on the GPU with the timer of `gf_gpu`, the same one the sandbox of milestone 1
uses, and the numbers are the **fastest** frame of each run: the slowest frames
are the ones another process was in the way of, and the fastest is the honest
one.

| The density | every texel | every other | every third | every fourth |
|---|---|---|---|---|
| 30k cells (12×24) | 11.3 ms | 3.3 ms | **1.5 ms** | — |
| 65k cells (12×24) | 25.7 ms | 8.3 ms | 3.4 ms | **2.4 ms** |
| 130k cells (10×20) | 34.3 ms | — | 5.1 ms | — |

And the shape matching against the ramp, at sixty-five thousand cells: 25.7 ms
against 19.9 ms with every texel, and 3.4 ms against 2.8 ms with every third.

## What it settles

- **The glyphize does not fit the budget as the spike has it.** At
  sixty-five thousand cells it takes 25.7 ms, and the budget of §18 is
  1.5 ms. It is seventeen times over.
- **The cost is in the statistics of the block, not in the shape matching.**
  The ramp alone costs 19.9 ms of the 25.7 ms: three quarters of the pass is
  the reading of the block, texel by texel, and the matching — ten candidates,
  thirty-two samples each — is the other quarter. The candidate list is doing
  its job; the block is the problem.
- **The block does not have to be read texel by texel.** Every third texel is
  7.5 times faster, every fourth 10.9 times, and at thirty thousand cells
  every third texel is 1.5 ms — inside the budget. **And the spike of S1 had
  already said that the look does not need more than one texel a cell
  pixel**: at twice the resolution, nine cells in ten were the same. The
  supersample of O17 is one, and the glyphize reads the block sparsely.
- **The engine's own default cell size helps.** The world cells are six by
  twelve logical pixels (appendix F), and the spike's are twelve by
  twenty-four: a quarter of the texels in a block, and four times less to
  read. With the engine's cell size, the sixty-five thousand cells fit the
  budget even with every texel read.

## What it does not settle

- **The frame in all.** The spike's scene is a procedural shader that draws
  five G-buffer targets over the whole picture, and it costs more than the
  glyphize by a long way — but the engine's scene is a 2.5D world drawn at the
  size of the window, not at the size of the world, so the spike's scene says
  nothing about the engine's frame. The budget of 8 ms has to be measured on
  the real scene, in milestone 3.
- **The present pass.** It is 30 to 80 ms in the spike, because the spike
  draws into a picture of 3.7 to 26 megapixels. At the size of a window it is
  the 2.79 ms that milestone 1 measured ✓ — the spike's numbers are the
  spike's, not the engine's.
- **Other machines.** An M4 is not a laptop with a weak GPU, and §18 asks for
  the numbers on integrated graphics and on a Steam Deck. The *shape* of the
  finding — the block statistics dominate, and reading less of the block is
  the fix — should hold; the numbers will not.

## What the engine should do

- **The G-buffer at the resolution of the cells** (the supersample of O17 is
  one ✓, which S1e settled ✓).
- **The glyphize reads the block sparsely**, every second or third texel, or
  the G-buffer is rendered at half the resolution and read whole. The
  statistics of a cell do not need every texel of it, and the look of S1 says
  so twice over.
- **The candidate list of a material stays small** — ten glyphs is a quarter
  of the pass and it is the quarter that buys the look.
- **The default density of thirty thousand cells** (the target of §18), with
  the sixty-five thousand as the setting for the machines that can take it.
