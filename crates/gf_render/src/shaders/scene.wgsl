// The scene pass: the tiles and the sprites of the world drawn into the
// G-buffer.
//
// One instance is one thing: a tile or a sprite. Both are a parallelogram
// in the space of the projection, where the camera's own ground point is
// the origin and the world ahead of it is up the screen, which is the
// negative y (docs/architecture.md 7.1). The fragment stage writes the
// four targets of the G-buffer: the colour, the normal, the depth and the
// material of the surface (docs/architecture.md 8.3).
//
// A tile lies on the ground and takes its colour from the tileset. A
// sprite stands up and takes its colour from a frame of a sheet, which is
// one layer of a 2D array texture; the pixels the frame does not cover
// are cut out, so a pixel of the picture belongs to one surface and the
// G-buffer stays coherent.
//
// The struct of an instance is not in this file: its layout is the one
// the Rust side defines (`gf_render::scene::TileInstance`), and the
// offsets of the two are held together by the tests, the way the layer
// uniforms are.

struct Viewport {
    // How many pixels the picture is, wide and tall.
    size: vec2<f32>,
    padding: vec2<f32>,
};

@group(0) @binding(0) var<uniform> viewport: Viewport;
@group(1) @binding(0) var sheets: texture_2d_array<f32>;
@group(1) @binding(1) var sheets_samp: sampler;
// The maps of the painted layers: the colour, the way the surface faces,
// the depth of a pixel, the material and the glow. One layer a texture
// set, and a map the set does not have is filled with its default by the
// renderer, so there is no branch here for a missing map.
@group(2) @binding(0) var painted_albedo: texture_2d_array<f32>;
@group(2) @binding(1) var painted_normal: texture_2d_array<f32>;
@group(2) @binding(2) var painted_depth: texture_2d_array<f32>;
@group(2) @binding(3) var painted_material: texture_2d_array<u32>;
@group(2) @binding(4) var painted_emissive: texture_2d_array<f32>;
@group(2) @binding(5) var painted_shadow: texture_2d_array<f32>;

struct Varying {
    @builtin(position) position: vec4<f32>,
    // The depth of the surface, interpolated over it: it is linear in the
    // forward axis for a tile and in the up axis for a sprite, and the GPU
    // carries it across the quad.
    @location(0) depth: f32,
    @location(1) @interpolate(flat) albedo: u32,
    @location(2) @interpolate(flat) normal: u32,
    @location(3) @interpolate(flat) material: u32,
    @location(4) @interpolate(flat) kind: u32,
    @location(5) @interpolate(flat) frame_at: vec2<u32>,
    @location(6) @interpolate(flat) frame_size: vec2<u32>,
    @location(7) @interpolate(flat) layer: u32,
    // How much a unit of the depth map moves the depth of a pixel, in the
    // units of the depth of the layer (a painted layer).
    @location(9) @interpolate(flat) depth_scale: f32,
    // Where the fragment is on the quad, from zero to one each way.
    @location(8) uv: vec2<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vertex: u32,
    @location(0) origin: vec2<f32>,
    @location(1) edge_x: vec2<f32>,
    @location(2) edge_y: vec2<f32>,
    @location(3) depth: f32,
    @location(4) depth_v: f32,
    @location(5) albedo: u32,
    @location(6) normal: u32,
    @location(7) material: u32,
    @location(8) kind: u32,
    @location(9) frame_at: vec2<u32>,
    @location(10) frame_size: vec2<u32>,
    @location(11) depth_scale: f32,
    @location(12) layer: u32,
) -> Varying {
    // The corner of the quad this vertex is: two triangles cover the
    // parallelogram, six vertices, and the first of them is the near
    // corner, where the two edges meet.
    let sx = select(0.0, 1.0, vertex == 1u || vertex == 3u || vertex == 4u);
    let sy = select(0.0, 1.0, vertex == 2u || vertex == 4u || vertex == 5u);
    let pixel = origin + edge_x * sx + edge_y * sy;

    var out: Varying;
    // The picture in pixels: the camera's own ground point is its bottom
    // left corner, so a projection x is so many pixels from the left,
    // and a projection y, which is negative going up, is so many pixels
    // above the bottom. The driver wants the corners of the window at
    // the corners of the clip box.
    out.position = vec4<f32>(
        pixel.x / viewport.size.x * 2.0 - 1.0,
        -pixel.y / viewport.size.y * 2.0 - 1.0,
        0.0,
        1.0);
    out.depth = depth + depth_v * sy;
    out.albedo = albedo;
    out.normal = normal;
    out.material = material;
    out.kind = kind;
    out.frame_at = frame_at;
    out.frame_size = frame_size;
    out.layer = layer;
    out.depth_scale = depth_scale;
    // The image of a sheet has its first row at the top, and the sprite
    // stands from its feet up, so the base of the sprite is the bottom of
    // the frame: the v of the texture runs against the v of the quad.
    out.uv = vec2<f32>(sx, 1.0 - sy);
    return out;
}

/// A packed colour, as the engine stores it: sRGB in four bytes, red in
/// the low byte. The same unpack the present pass does.
fn unpack_rgba8(colour: u32) -> vec4<f32> {
    return vec4<f32>(
        f32((colour >>  0u) & 255u),
        f32((colour >>  8u) & 255u),
        f32((colour >> 16u) & 255u),
        f32((colour >> 24u) & 255u)) / 255.0;
}

/// An sRGB colour as linear light.
///
/// The tileset holds the colours the way an artist thinks of them, in
/// sRGB, and the G-buffer stores them the same way; between the two the
/// surface is lit in linear light (docs/architecture.md 8.9). The
/// transfer function is the one of `gf_core::dmath`, so that the shader
/// and the reference rasteriser agree.
fn srgb_to_linear(value: vec3<f32>) -> vec3<f32> {
    let low = value / 12.92;
    let high = pow((value + 0.055) / 1.055, vec3<f32>(2.4));
    return select(low, high, value > vec3<f32>(0.04045));
}

struct FragmentOut {
    @location(0) albedo: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) depth: f32,
    @location(3) material: u32,
    @location(4) emissive: vec4<f32>,
    // How much of the light reaches the pixel: one for a surface that
    // says nothing about it, and what the shadow map of a painted layer
    // says for a pixel of one.
    @location(5) shadow: f32,
};

@fragment
fn fs_main(surface: Varying) -> FragmentOut {
    var out: FragmentOut;
    if (surface.kind == 1u) {
        // The sprite: the frame of the sheet, and the pixels it does not
        // cover are cut out.
        let size = vec2<f32>(textureDimensions(sheets));
        let place = (vec2<f32>(surface.frame_at) + surface.uv * vec2<f32>(surface.frame_size)) / size;
        let colour = textureSample(sheets, sheets_samp, place, surface.layer);
        if (colour.a < 0.5) {
            discard;
        }
        // The sheet is an sRGB texture, so what comes back of it is
        // already linear light; the albedo target is sRGB, and the driver
        // encodes on the way out. The way a sprite faces and the material
        // of it are said by the sheet, for the whole picture.
        out.albedo = vec4<f32>(colour.rgb, 1.0);
        out.normal = unpack_rgba8(surface.normal);
        out.depth = surface.depth;
        out.material = surface.material;
        out.emissive = vec4<f32>(0.0, 0.0, 0.0, 0.0);
        out.shadow = 1.0;
    } else if (surface.kind == 2u) {
        // The painted layer: every pixel of the picture says what it is,
        // from the maps of the texture set. The maps are the layer of the
        // textures that `layer` names, and a set that is smaller than the
        // textures sits in the top left of its layer, so the place is
        // named in the pixels of the maps and the size of them.
        let dims = vec2<f32>(textureDimensions(painted_albedo, 0));
        let place = (vec2<f32>(surface.frame_at) + surface.uv * vec2<f32>(surface.frame_size)) / dims;
        let pixel = vec2<u32>(place * dims);
        let colour = textureLoad(painted_albedo, pixel, surface.layer, 0);
        if (colour.a < 0.5) {
            discard;
        }
        out.albedo = vec4<f32>(colour.rgb, 1.0);
        out.normal = vec4<f32>(textureLoad(painted_normal, pixel, surface.layer, 0).rgb, 1.0);
        // The depth of the pixel is the depth of the plane of the layer
        // plus what the map says: the picture can lean towards the
        // camera, or bulge.
        let depth_map = textureLoad(painted_depth, pixel, surface.layer, 0).r;
        out.depth = surface.depth + depth_map * surface.depth_scale;
        out.material = textureLoad(painted_material, pixel, surface.layer, 0).r;
        let glow = textureLoad(painted_emissive, pixel, surface.layer, 0);
        out.emissive = vec4<f32>(glow.rgb * glow.a, 1.0);
        out.shadow = textureLoad(painted_shadow, pixel, surface.layer, 0).r;
    } else {
        // The tile: the tileset holds its colour in sRGB, and the target
        // stores it back the way the tileset wrote it. The way a tile
        // faces and the material of it are said by the tileset, for the
        // whole tile.
        let srgb = unpack_rgba8(surface.albedo);
        out.albedo = vec4<f32>(srgb_to_linear(srgb.rgb), srgb.a);
        out.normal = unpack_rgba8(surface.normal);
        out.depth = surface.depth;
        out.material = surface.material;
        out.emissive = vec4<f32>(0.0, 0.0, 0.0, 0.0);
        out.shadow = 1.0;
    }
    return out;
}
