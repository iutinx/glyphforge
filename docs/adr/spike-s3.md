# Spike S3 — does the text of the UI stay readable over a busy world?

The risk spike of architecture.md §18, run in the same spike as S1, S8 and S2.
The question:

> Does UI text stay readable over a busy world layer?

**Status: done.** The measure is done, and so is the answer: with a backplate,
yes; without one, the text disappears where the world glows.

The code is in `spikes/glyphize_s1` and is throwaway, like the rest of the
spike. This file is what survives.

## What was built

- **A UI layer over the world** — a panel of text (a title, a number, a hint),
  with a cell size of its own: ten by twenty pixels, where the world is twelve
  by twenty-four. The panel sits over the wall of the world, which is the
  busiest part of it: the lit windows are the brightest thing in the picture.
- **The compositing the engine was missing.** A layer painted the whole
  target, so the second layer of a frame erased the first. The present pass
  now draws several layers in one pass, and the ones after the first blend
  over it — the cells of the UI that are not there let the world show through.
- **The readability checker** — the contrast between the ink of the text and
  whatever is behind it, the worst case and the middle over the whole panel.
  The ratio is the one of the accessibility standards: one is the same
  colour, and it grows with the difference between the brightnesses. The
  threshold the standards ask of ordinary text is 4.5.

## The measure

The panel over the lit windows of the wall, with the backplate of the UI at
different opacities:

| The backplate | The worst contrast | The middle |
|---|---|---|
| none | **1.0** | 1.0 |
| a quarter opaque | 1.74 | 1.74 |
| half opaque | 3.47 | 3.50 |
| three quarters opaque | 7.98 | 8.03 |
| opaque | **15.76** | 16.05 |

![the text over the world, with an opaque backplate](pictures/spike-s3/ui-with-backplate.png)

## What it settles

- **Without a backplate the text is not readable.** The contrast is 1.0: over
  the lit windows the ink of the text is the same colour as the world behind
  it, and the text is gone. Not "hard to read" — *gone*.

  ![the text over the world, with no backplate](pictures/spike-s3/ui-without-a-backplate.png)

- **The backplate has to be about three quarters opaque.** At half, the
  contrast is 3.5 and the text does not pass the threshold of the
  accessibility standards; at three quarters it is 8.0 and it passes with
  room to spare. So the scrim of the mitigation is not a decoration: it is
  the difference between text that reads and text that does not.

  ![the text over the world, with a half-opaque backplate](pictures/spike-s3/ui-with-a-scrim.png)

- **The engine needs the UI layer to blend.** That is now a capability of
  the present pass, and the spike is the reason for it: the UI layer of
  architecture.md §12 could not be drawn over anything at all.

## What it does not settle

- **Other panels, other worlds.** The checker measures one panel over one
  picture. The engine's own checker (the acceptance of milestone 6 wants
  "readability checker passes on all UI") has to run over every panel of the
  game, and the number the spike found is the number it should be measured
  against.
- **The cell size of the UI.** The spike used ten by twenty pixels over a
  world of twelve by twenty-four — the two grids do not line up, so the
  world beats against the panel underneath it. The engine's own numbers are
  six by twelve for the world and ten by twenty for the UI, and they do not
  line up either. Whether that is seen is the eye's business, and the spike
  does not settle it.
- **The glow.** The lit windows of the spike are the emissive of the G-buffer
  and they are bright, which is the worst case for the text. A real game
  will have bloom and CRT over them, and the UI layer is excluded from those
  (architecture.md §12) — which the spike cannot show, because it has no
  effects yet.
