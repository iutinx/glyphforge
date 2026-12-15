# Texture set files (`*.texture.ron`)

The maps of a painted layer (docs/architecture.md 7.3): the colour of a
picture standing in the world, and — for every pixel of it — the way the
surface faces, how deep it is, which material it is and how much of it
glows.

```ron
(
    version: 1,
    albedo: "cliff_albedo.png",
    normal: Some("cliff_normal.png"),
    depth: Some("cliff_depth.png"),
    material: Some("cliff_material.png"),
    depth_scale: 128,
)
```

## Fields

| Field | Meaning |
|-------|---------|
| `version` | The version of the format. Version 1 is the first. |
| `albedo` | The colour map, **required**. RGB or RGBA of eight bits a channel, sRGB. |
| `normal` | The normal map, RGB. The way the surface faces at every pixel, encoded the way the G-buffer holds it (`n * 0.5 + 0.5`, so the middle of a channel is nothing). |
| `depth` | The depth map, grayscale. How much deeper a pixel is than the plane of the layer, as a share of `depth_scale`. |
| `material` | The material map, grayscale. The index of the material of a pixel, in the order the materials are loaded. |
| `emissive` | The glow map, RGB. The light a pixel gives off. |
| `shadow` | The baked shadow map, grayscale. How much of the light reaches a pixel: black is shadow, white is light. It is written into the shadow target of the G-buffer, and the lighting pass multiplies the light of the pixel by it. |
| `depth_scale` | How much a unit of the depth map is, in sub-units of the world (256 sub-units is one unit). Default `128`. |

Every map of the set is the size of the colour map, and a map of another
size is refused with the two sizes in the message. A map the set does not
have is a default at run time: a surface that faces the camera, a depth of
nothing, the first material, and no glow. A set of a colour alone is a
working painted layer.

## Making the maps

The colour and the material are painted or rendered; the normal and the
depth can be **derived from a height map** with the tool of the engine:

```sh
gf_assetc derive-maps games/sandbox/assets/painted/cliff_height.png \
    --out games/sandbox/assets/painted --name cliff \
    --albedo cliff_albedo.png --material cliff_material.png --depth-scale 128
```

It writes `<name>_normal.png` (RGBA) and `<name>_depth.png` (gray), and, when
a colour map is named, `<name>.texture.ron`. The derivation is a pure
function of the bytes of the map, so the maps of a set can be rebuilt in the
continuous integration. `--strength` says how much the height leans the
normal.

`tools/blender/make_demo_painted_layer.py` is how the demo set of the
sandbox was made, and `tools/blender/export_painted_layer.py` is how a
rendered scene of Blender is written out as a set: the five passes, and the
descriptor that names them.

## Reading a map of another shape

A colour map is RGB or RGBA. A **value** map (the depth, the material and
the shadow) is grayscale, and an RGB one is taken by its red channel: the Z
pass of a renderer is gray, and an indexed map is the one channel that says
it. A PNG of another depth than eight bits a channel is refused.