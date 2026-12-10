// The scene pass: the tiles of the world drawn into the G-buffer.
//
// One instance is one tile: a parallelogram in the space of the
// projection, where the camera's own ground point is the origin and the
// world ahead of it is up the screen, which is the negative y
// (docs/architecture.md 7.1). The fragment stage writes the four
// targets of the G-buffer: the colour, the normal, the depth and the
// material of the tile (docs/architecture.md 8.3).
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

struct Varying {
    @builtin(position) position: vec4<f32>,
    // The depth of the tile, interpolated over it: it is linear in the
    // forward axis, and the GPU carries it across the quad.
    @location(0) depth: f32,
    @location(1) @interpolate(flat) albedo: u32,
    @location(2) @interpolate(flat) normal: u32,
    @location(3) @interpolate(flat) material: u32,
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
) -> Varying {
    // The corner of the tile this vertex is: two triangles cover the
    // parallelogram, six vertices, and the first of them is the near
    // corner, where the two edges of the tile meet.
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
};

@fragment
fn fs_main(tile: Varying) -> FragmentOut {
    var out: FragmentOut;
    // The colour: the tileset holds it in sRGB, the lighting reads it as
    // linear light, and the sRGB target stores it back the way the
    // tileset wrote it.
    let srgb = unpack_rgba8(tile.albedo);
    out.albedo = vec4<f32>(srgb_to_linear(srgb.rgb), srgb.a);
    // The normal: already encoded, the way the G-buffer stores it.
    out.normal = unpack_rgba8(tile.normal);
    out.depth = tile.depth;
    out.material = tile.material;
    return out;
}
