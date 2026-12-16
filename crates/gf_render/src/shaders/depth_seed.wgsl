// The depth seed: the G-buffer's depth, remapped into the hardware depth
// attachment the mesh pass tests against (ADR 0009, D6).
//
// The G-buffer's depth is a colour target, and the scene pass does not
// test against it: the painter's order rules there. A mesh has to sort
// against the tiles and the painted layers by the same value they wrote,
// so the attachment is seeded from it, and the value is the one number
// both sides have to agree on: the sort key over the far plane.
//
// The pass is separate from the mesh pass because it *reads* the
// G-buffer's depth while the mesh pass *writes* it, and the same texture
// cannot be both a sampled binding and a writable attachment in one pass.
//
// A pixel that nothing drew holds a key of zero, which is the camera
// plane: the clear of the G-buffer is "as near as the camera" and so is
// the seed of it. A mesh in front of the background therefore wins the
// depth test, and a mesh exactly at the camera plane ties with it, which
// is why the mesh pass tests `LessEqual` and not `Less`.

struct Frame {
    // How many pixels the picture is, wide and tall.
    size: vec2<f32>,
    // Where the camera is, in the units of the world.
    camera: vec2<f32>,
    // How many pixels a unit of the world is, with the zoom of the camera.
    scale: f32,
    // How much a step forward is on the screen, and how much a step up.
    k_depth: f32,
    k_height: f32,
    // How much a step forward counts in the sort key, and a step up.
    depth_a: f32,
    depth_b: f32,
    // How high the camera is.
    camera_height: f32,
    // The far plane of the hardware depth, in the units of the sort key.
    far: f32,
    // How long the world has been drawn, in seconds.
    time: f32,
    padding: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;
// The depth the scene pass wrote: the sort key of the surface of a pixel,
// in the units of the world. It is not filtered: the seed reads the pixel
// of the fragment, whole.
@group(1) @binding(0) var gbuffer_depth: texture_2d<f32>;
// The colour the scene pass wrote, for the one thing the depth cannot
// say: whether anything was drawn at the pixel at all. The depth of a
// pixel that nothing drew is zero, which is the camera plane, the same
// value as a surface that stands exactly at the camera; the alpha of the
// colour is what tells them apart, because a surface writes one and
// nothing writes zero.
@group(1) @binding(1) var gbuffer_albedo: texture_2d<f32>;

struct SeedOut {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> SeedOut {
    // A fullscreen triangle: three corners outside the picture, and the
    // part of it inside is the picture. One draw, no vertex buffer.
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: SeedOut;
    out.position = vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

@fragment
fn fs_main(@builtin(position) pixel: vec4<f32>) -> @builtin(frag_depth) f32 {
    // The place of the fragment is its own pixel: the texel of the
    // fragment is its position, and the position is in pixels with the
    // origin at the top left of the picture.
    let place = vec2<u32>(u32(pixel.x), u32(pixel.y));
    let key = textureLoad(gbuffer_depth, place, 0).r;
    let drawn = textureLoad(gbuffer_albedo, place, 0).a > 0.5;
    // A pixel that nothing drew is the far end of the depth, so that what
    // is drawn in front of it wins the test. A pixel that something drew
    // is the key over the far plane, which is the same number the vertex
    // stage of the mesh pass writes to the clip z, so the two sort
    // together.
    return select(1.0, key / frame.far, drawn);
}
