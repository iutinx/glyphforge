#!/usr/bin/env python3
"""Makes the demo painted layer of the sandbox.

A painted layer needs a colour map, and a height map to derive the normal
and the depth from (docs/architecture.md 11.8). This script writes the two
of them -- the colour of a wall of rock with a band of moss at its foot,
and the height of a wall that leans out at the top -- and then the maps are
derived from the height with the engine's own tool:

    python3 tools/blender/make_demo_painted_layer.py
    cargo run -p gf_assetc -- derive-maps \\
        games/sandbox/assets/painted/cliff_height.png \\
        --out games/sandbox/assets/painted --name cliff \\
        --albedo cliff_albedo.png --depth-scale 128

The material map is written here too: the tool derives the normal and the
depth, and the material is a painting of its own (a wall of rock, and the
moss at its foot).

The script writes no file it is not told to: run it from the root of the
repository.
"""

from __future__ import annotations

import math
import struct
import zlib
from pathlib import Path

WIDTH = 96
HEIGHT = 64
OUT = Path("games/sandbox/assets/painted")


def png(path: Path, width: int, height: int, channels: int, pixels: list[list[int]]) -> None:
    """Writes a PNG of eight bits a channel, with no filter and deflate."""
    color = {1: 0, 3: 2, 4: 6}[channels]
    raw = bytearray()
    for y in range(height):
        raw.append(0)  # no filter
        for x in range(width):
            raw.extend(pixels[y][x][:channels])

    def chunk(kind: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
        )

    header = struct.pack(">IIBBBBB", width, height, 8, color, 0, 0, 0)
    body = b"".join(
        [
            b"\x89PNG\r\n\x1a\n",
            chunk(b"IHDR", header),
            chunk(b"IDAT", zlib.compress(bytes(raw), 9)),
            chunk(b"IEND", b""),
        ]
    )
    path.write_bytes(body)


def smoothstep(edge0: float, edge1: float, value: float) -> float:
    t = min(1.0, max(0.0, (value - edge0) / (edge1 - edge0)))
    return t * t * (3.0 - 2.0 * t)


def noise(x: float, y: float) -> float:
    """A cheap deterministic value noise: the sum of a few waves."""
    return (
        math.sin(x * 0.31 + y * 0.17) * 0.5
        + math.sin(x * 0.11 - y * 0.29 + 1.7) * 0.3
        + math.sin(x * 0.73 + y * 0.61 + 3.1) * 0.2
    )


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)

    albedo: list[list[int]] = []
    height: list[list[int]] = []
    material: list[list[int]] = []

    for y in range(HEIGHT):
        row_colour: list[int] = []
        row_height: list[int] = []
        row_material: list[int] = []
        for x in range(WIDTH):
            u = x / (WIDTH - 1)
            v = y / (HEIGHT - 1)
            grain = noise(x, y)

            # The height: a wall that leans out towards its top, with the
            # grain of the rock on it.
            lean = 1.0 - smoothstep(0.0, 0.55, v)
            bulge = math.sin(u * math.pi) * 0.18
            row_height.append(
                [
                    int(
                        round(
                            min(1.0, max(0.0, lean * 0.85 + bulge + grain * 0.06)) * 255
                        )
                    )
                ]
            )

            # The colour: the rock, darker at the foot, with the strata of
            # the height.
            strata = 0.5 + 0.5 * math.sin(v * 26.0 + grain * 2.0)
            base = 118 + int(strata * 26) + int(grain * 12)
            row_colour.append(
                [
                    max(0, min(255, base - 6)),
                    max(0, min(255, base - 2)),
                    max(0, min(255, base + 12)),
                    255,
                ]
            )

            # The material: the rock, and the moss at the foot of the
            # wall. The numbers are the places of the materials in the
            # order the sandbox loads them: five is `wall`, and one is
            # `grass`.
            row_material.append([1 if v > 0.82 else 5])

        albedo.append(row_colour)
        height.append(row_height)
        material.append(row_material)

    png(OUT / "cliff_albedo.png", WIDTH, HEIGHT, 4, albedo)
    png(OUT / "cliff_height.png", WIDTH, HEIGHT, 1, height)
    png(OUT / "cliff_material.png", WIDTH, HEIGHT, 1, material)
    print(f"wrote the colour, the height and the material of the demo to {OUT}")


if __name__ == "__main__":
    main()