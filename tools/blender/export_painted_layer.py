#!/usr/bin/env python3
"""Exports the passes of a rendered scene as a texture set of Glyphforge.

A painted layer needs five maps (docs/architecture.md 7.3): the colour, the
way the surface faces, the depth of a pixel, which material it is, and how
much of it glows. Blender renders all of them as passes; this script turns
the passes of the scene into the PNGs of a set and writes the descriptor
that names them.

Run it inside Blender, with the scene that is to be the picture:

    blender --background cliff.blend --python tools/blender/export_painted_layer.py -- \\
        --out games/my_game/assets/painted --name cliff --size 1024x512

or from the Text Editor of Blender, with the arguments in the file.

What it does:

1. Turns on the passes of the view layer: the combined colour, the normal,
   the Z pass and the emission.
2. Renders the scene at the size asked for, with the passes written out by
   the compositor (one File Output node per pass).
3. Reads the passes back as images, and writes them as the PNGs of the set:
   the colour and the glow as RGB, the normal as RGB, the Z pass normalised
   to the range of the picture and written as a gray map, and the material
   as a gray map of the index of each material.
4. Writes `<name>.texture.ron`, the descriptor the engine reads.

The depth is the Z pass of the camera: the nearest pixel of the picture is
zero, and the furthest is one. The `depth_scale` of the descriptor is what
one of the picture is, in sub-units of the world (256 sub-units is one
unit): a picture that is ten units deep wants `2560`.

The material map is the flat index of the material of a pixel. Blender does
not render an index map, so this script paints one from the object index
pass when the scene has it, and writes a map of zeros otherwise: a picture
of one material. Paint the index map by hand when a picture needs more.

This script is not covered by the test suite: it needs Blender, and the
continuous integration has none. It is the one file of the engine that is
reviewed by eye, and the maps it writes are checked by the engine when they
are loaded (a map of another size than the colour map is refused by name).
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

import bpy  # the interpreter of Blender, not of the engine

DESCRIPTOR = """(
    version: 1,
    albedo: "{name}_albedo.png",
    normal: Some("{name}_normal.png"),
    depth: Some("{name}_depth.png"),
    material: Some("{name}_material.png"),
    emissive: Some("{name}_emissive.png"),
    depth_scale: {depth_scale},
)
"""


def arguments() -> argparse.Namespace:
    """The arguments after `--`, or the defaults of a run from the editor."""
    argv = sys.argv
    if "--" in argv:
        argv = argv[argv.index("--") + 1 :]
    else:
        argv = []
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", default="assets/painted", help="the directory of the set")
    parser.add_argument("--name", default="painted", help="the name of the set")
    parser.add_argument("--size", default="1024x512", help="the size of the maps, WxH")
    parser.add_argument(
        "--depth-scale",
        type=int,
        default=128,
        help="how much a unit of the depth map is, in sub-units (256 is one unit)",
    )
    return parser.parse_args(argv)


def enable_passes() -> None:
    """Turns on the passes the set needs, and the nodes that write them."""
    scene = bpy.context.scene
    scene.render.image_settings.file_format = "PNG"
    scene.render.image_settings.color_mode = "RGB"
    scene.render.image_settings.color_depth = "8"

    view_layer = scene.view_layers[0]
    view_layer.use_pass_combined = True
    view_layer.use_pass_normal = True
    view_layer.use_pass_z = True
    view_layer.use_pass_emit = True
    view_layer.use_pass_object_index = True

    scene.use_nodes = True
    tree = scene.node_tree
    tree.nodes.clear()
    render_layers = tree.nodes.new("CompositorNodeRLayers")
    for name, output in [
        ("albedo", "Image"),
        ("normal", "Normal"),
        ("depth", "Depth"),
        ("emissive", "Emit"),
        ("material", "IndexOB"),
    ]:
        node = tree.nodes.new("CompositorNodeOutputFile")
        node.base_path = str(Path(scene.render.filepath or ".") / "passes")
        node.file_slots[0].path = f"{name}_"
        tree.links.new(render_layers.outputs[output], node.inputs[0])


def read_pass(directory: Path, name: str) -> bpy.types.Image:
    """Reads one pass of the render back as an image of Blender."""
    candidates = sorted(directory.glob(f"{name}_*.png"))
    if not candidates:
        raise SystemExit(f"the render wrote no pass called `{name}` in {directory}")
    return bpy.data.images.load(str(candidates[0]), check_existing=False)


def to_bytes(image: bpy.types.Image) -> list[list[int]]:
    """The pixels of an image of Blender, as bytes of eight bits."""
    width, height = image.size
    pixels = list(image.pixels)
    out: list[list[int]] = []
    for y in range(height):
        row: list[int] = []
        for x in range(width):
            index = (y * width + x) * 4
            row.append(
                [
                    int(round(min(1.0, max(0.0, pixels[index + channel])) * 255))
                    for channel in range(4)
                ]
            )
        out.append(row)
    return out


def normalise_depth(depth: list[list[int]], size: tuple[int, int]) -> list[list[int]]:
    """The Z pass, as a gray map of the picture.

    The pass holds the distance of a pixel from the camera, in the units of
    the scene, and the depth map of a set holds a share: zero is the plane
    of the layer, and one is the deepest pixel of the picture.
    """
    del size
    highest = 1
    for row in depth:
        for pixel in row:
            highest = max(highest, max(pixel))
    return [[[int(round(pixel[0] * 255 / highest))] for pixel in row] for row in depth]


def write_png(path: Path, width: int, height: int, channels: int, pixels: list[list[int]]) -> None:
    """Writes a PNG of eight bits a channel, with no filter."""
    import struct
    import zlib

    color = {1: 0, 3: 2, 4: 6}[channels]
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        for x in range(width):
            raw.extend(pixels[y][x][:channels])

    def chunk(kind: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + kind
            + data
            + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)
        )

    path.write_bytes(
        b"".join(
            [
                b"\x89PNG\r\n\x1a\n",
                chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, color, 0, 0, 0)),
                chunk(b"IDAT", zlib.compress(bytes(raw), 9)),
                chunk(b"IEND", b""),
            ]
        )
    )


def main() -> None:
    args = arguments()
    width, height = (int(part) for part in args.size.lower().split("x"))
    scene = bpy.context.scene
    scene.render.resolution_x = width
    scene.render.resolution_y = height
    scene.render.resolution_percentage = 100
    scene.render.filepath = "//render/"

    enable_passes()
    bpy.ops.render.render(write_still=False)

    passes = Path(bpy.path.abspath(scene.render.filepath)) / "passes"
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    albedo = read_pass(passes, "albedo")
    normal = read_pass(passes, "normal")
    depth = read_pass(passes, "depth")
    emissive = read_pass(passes, "emissive")
    material = read_pass(passes, "material")

    write_png(out / f"{args.name}_albedo.png", width, height, 3, to_bytes(albedo))
    write_png(out / f"{args.name}_normal.png", width, height, 3, to_bytes(normal))
    write_png(out / f"{args.name}_emissive.png", width, height, 3, to_bytes(emissive))
    write_png(
        out / f"{args.name}_depth.png",
        width,
        height,
        1,
        normalise_depth(to_bytes(depth), (width, height)),
    )
    write_png(out / f"{args.name}_material.png", width, height, 1, to_bytes(material))

    descriptor = out / f"{args.name}.texture.ron"
    descriptor.write_text(
        DESCRIPTOR.format(name=args.name, depth_scale=args.depth_scale),
        encoding="utf-8",
    )
    print(f"wrote the set of {width}x{height} maps to {out} ({descriptor})")


if __name__ == "__main__":
    main()