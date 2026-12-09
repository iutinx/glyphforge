# Spike S8 — the camera against the shimmer

The risk spike of architecture.md §18, run in the same spike as S1 (the
glyphize). The question:

> What should the camera do when it moves, so that a world of glyphs does
> not twinkle?

**Status: in progress.** The measure is done; the verdict of the author is not.

The code is in `spikes/glyphize_s1` and is throwaway, like the rest of the
spike. This file is what survives.

## The question

Architecture.md §7.5 leaves the snap of the camera open, and O16 asks for the
default. The three candidates are:

- **`CameraSnap::None`** — the camera moves freely. The world slides under the
  cells, and the glyph of a cell changes with it: the picture twinkles.
- **`CameraSnap::ToCell`** — the camera moves a whole cell at a time. The
  cells under it stay the same until it does: the picture is still, and then
  it moves all at once.
- **The hybrid** — the G-buffer's origin is quantised to a quarter of a cell.
  The picture moves in smaller steps, and it moves more often.

## What was built

- **The snap is a setting of the camera**, in the design units of the world, so
  that it is the same whatever the size of the picture.
- **The shimmer is measured, not looked at.** After every frame the cells are
  read back from the GPU and the ones whose glyph has changed are counted.
  A frame is quiet when few cells change; a frame is loud when many do.
- **The hysteresis** (architecture.md §9.1, `cells.world.prev`): the glyph of
  the last frame stays, if it is nearly as good as the one that was chosen.
  A cell that is on the edge of two glyphs keeps the one it had.

## The measure

Twelve thousand cells in the picture, a pan of one design unit a frame, and
the cells that change a frame — with the worst frame beside it.

| The hysteresis | The free camera | A cell | A quarter of a cell |
|---|---|---|---|
| none | 104, worst 142 | 33, worst 425 | 66, worst 205 |
| 0.15 | 34, worst 72 | 16, worst 207 | 28, worst 125 |
| 0.5 | 16, worst 53 | 6, worst 79 | 15, worst 67 |

## What it settles

- **The hysteresis does more for the shimmer than the snap does.** It cuts the
  changes of a free camera by three, and it halves the jump of a snapped one.
  The engine should have it on by default (0.15, appendix F), and the snap is
  the second line of defence.
- **The snap is a trade, and the trade is the same at every speed.** A free
  camera twinkles evenly: many cells change a frame, and no frame is much
  worse than the others. A snapped camera is still most of the time, and then
  a third of the picture moves at once.
- **The quarter of a cell is the middle of the trade.** It changes less than
  a free camera and it jumps less than a whole cell — but it is still a
  trade, and the numbers do not say which of the three *looks* best.

## The verdict

The author judged the window with the camera moving, and the verdict is this:

- **The camera snaps to a quarter of a cell** (`CameraSnap::Quarter`), the
  hybrid of §7.5. It changes less than a free camera and it jumps less than a
  whole cell, and the world moves in steps small enough to read as movement.
- **The hysteresis is 0.15**, the value of appendix F. It does more for the
  shimmer than the snap does, and it is on by default.

So the default of O16 is the hybrid, and the engine's settings table gets
`camera_snap: Quarter` and `hysteresis: 0.15`.

## What it does not settle

- **The shimmer of the whole picture, not of the cells.** The measure counts
  the cells that change; it does not say how much of the change the eye sees.
  A cell in the sky changing from a dot to a colon is not the same thing as a
  window changing from a block to a bright one.
- **The shimmer of a moving *world*, not of a moving camera.** The spike pans
  the camera over a still world; a game where the world moves under a still
  camera has the same problem and the same answers, but they are worth
  measuring when the world moves.
