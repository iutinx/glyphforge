# Spike S1 — does glyphize look good?

The risk spike of architecture.md §18: the glyphize is the signature of the
engine and its main technical risk. This spike answers one question — does a
2.5D world, turned into cells, look like the reference?

**The code here is throwaway.** It is not in the crate graph of the engine, CI
does not test it, and it will be deleted when the spike is over. What
survives is `docs/adr/spike-s1.md`: what was tried, what it looked like, and
what the engine should do.

## What it does

1. **A scene.** A small 2.5D world — a plain with grass, a pool, a stone, a
   wall with lit windows, and the sky above it — drawn by a fragment shader
   into the five G-buffer targets of architecture.md §8.3: albedo, normal,
   depth, material and emissive. Nothing is lit there: the shade pass lights
   the G-buffer, the way the engine will.
2. **The glyphize.** A compute pass, one thread per cell, that works out the
   statistics of the block of G-buffer pixels the cell covers and picks a
   glyph for it. All three modes of architecture.md §9.3 are here: the ramp,
   the edge-aware ramp, and the shape matching.
3. **The present.** The present pass of the engine draws the cells, and the
   picture is written out as a PNG — or drawn in a window, where the knobs
   can be turned while the world is on the screen.

## Running it

```sh
cargo run --manifest-path spikes/glyphize_s1/Cargo.toml -- --png s1.png
cargo run --manifest-path spikes/glyphize_s1/Cargo.toml -- --window --size 1600x900
```

The run has to be made from the root of the repository: the atlas it draws
with is the baked one of the repository (`assets/fonts/bake`).

| The flag | What it does |
|---|---|
| `--png <file>` | Where to write the picture |
| `--lit <file>` | Where to write the world before the glyphize |
| `--window` | Open a window instead of writing a picture |
| `--seconds <n>` | How long the window stays open |
| `--size <WxH>` | The size of the picture, in pixels (2560×1440) |
| `--cell <WxH>` | The size of one cell, in pixels (12×24) |
| `--supersample <n>` | How many G-buffer pixels there are to a cell pixel (1) |
| `--camera <x,y>` | Where the camera looks, in design units (1280,720) |
| `--time <seconds>` | The time of the scene, for the water |
| `--mode <a\|b\|c>` | The mode of every material, past the opinion of each one |
| `--fallback <a\|b\|c>` | The mode of the materials that have no opinion (a) |
| `--edges` | Lay the edges over the glyph of the cell, whichever mode it is |
| `--normal <4\|8\|16>` | The normal of the G-buffer: eight bits, sixteen bits octahedral, or four bits as a control |
| `--snap <none\|cell\|quarter>` | How the camera is snapped to the cells |
| `--frames <n>` | How many frames the picture is measured over |
| `--pan <f>` | How far the camera goes a frame, in design units |
| `--dump <prefix>` | Where the frames of the measurement are written |
| `--hysteresis <f>` | How much worse the glyph of the last frame may be before it changes |
| `--stride <n>` | How many texels the block is read with: one, or every other |
| `--timing <n>` | Measure the parts of the frame over this many frames |
| `--gamma <f>` | The curve of the brightness that picks the glyph |
| `--edge-threshold <f>` | How strong an edge has to be before it is drawn |
| `--weight-shape <f>` | How much the shape of the glyph counts towards the match |
| `--weight-edge <f>` | How much the edge of the glyph counts towards the match |

## The keys of the window

| The key | What it does |
|---|---|
| the arrows | pan the world |
| `1`, `2`, `3` | the ramp, the edges, the shape matching, for every material |
| `0` | the modes of the materials, as they are written |
| `e` | the edges over the glyph of the cell |
| `[`, `]` | the curve of the brightness |
| `-`, `=` | how strong an edge has to be |
| `;`, `'` | how much the shape of the glyph counts |
| `,`, `.` | how much the edge of the glyph counts |
| `s` | the snap of the camera: free, a cell, or a quarter of a cell |
| `h` | the hysteresis, on and off |
| `p` | write the window out as a picture |
| `escape` | quit |

## The slices

- **S1a** — the scaffold, the scene, and mode A with one ramp. *Done.*
- **S1b** — the material table, the colour rules, and the ramp of each
  material. *Done.*
- **S1c** — mode B: the edge-aware ramp. *Done.*
- **S1d** — mode C: the shape matching, with the descriptors the baker baked.
  *Done.*
- **S1e** — the tuning, and the verdict. *Done.*
- **S8** — the camera against the shimmer, in the same spike. *Done.*
- **S2** — the performance at the target densities, in the same spike.
  *Done.*

## What it borrows from the engine

The spike is a workspace of its own, but it path-depends on the engine's
crates: the GPU context and the timer (`gf_gpu`), the present pass, the atlas
and the readback (`gf_render`), and the cell layout (`gf_cellgrid`). Only the
scene and the glyphize pass are new.
