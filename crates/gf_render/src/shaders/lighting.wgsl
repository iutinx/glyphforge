// The lighting pass: the G-buffer lit, in one fullscreen draw.
//
// The scene pass wrote what the world is made of — the colour of the
// surfaces, the way they face, how far away they are — and this pass
// turns that into light (docs/architecture.md 8.1, 8.3). It runs in
// screen space over the G-buffer, and the one thing it needs that the
// G-buffer does not say outright is where in the world a pixel is: the
// depth and the place of the pixel on the screen together say it, through
// the inverse of the projection (docs/architecture.md 7.1, 8.3). The
// formula is the one of `gf_world::projection::Projection25::unproject_at`,
// and the tests of the renderer hold the two together.
//
// The shading is the one the document gives: Lambert against the normal of
// the surface, the ambient light, and point lights that reach so far
// (docs/architecture.md 7.4). The ambient is two-tone — the sky's light for
// a surface that faces up and the ground's for one that faces down — and a
// scene may name a key light, a direction with no place and no falloff, the
// way a biome names its sun (ADR 0009, M13f). The lights are read, not
// sampled — the texel of the pixel is the one the lighting wants, exactly.

struct LightingUniforms {
    // How many pixels the picture is, wide and tall.
    size: vec2<f32>,
    // Where the camera is on the ground, in units.
    camera: vec2<f32>,
    // How much a step forward is on the screen, compared with a step to
    // the right.
    k_depth: f32,
    // How much a step up is on the screen.
    k_height: f32,
    // How much a step forward counts in the depth.
    depth_a: f32,
    // How much a step up counts in the depth.
    depth_b: f32,
    // The light of the world itself for a surface that faces up, in linear
    // light, already as bright as it is.
    ambient: vec4<f32>,
    // The light of the world itself for a surface that faces down; the
    // sky's when the scene has no ground colour, which is a flat ambient.
    ambient_ground: vec4<f32>,
    // How many pixels a unit of the world is, with the zoom.
    scale: f32,
    // How high the camera is, in units.
    camera_height: f32,
    // How many point lights the frame has.
    light_count: u32,
    // Padding, so that the key light follows on a sixteen byte edge.
    padding: f32,
    // The direction the key light comes from: x, y, z, and whether there
    // is one at all in the fourth number.
    key_direction: vec4<f32>,
    // The key light: the colour in linear light, and how bright out of one.
    key_colour: vec4<f32>,
};

struct GpuLight {
    // Where it is: the x, the forward y, the height, and how far it
    // reaches — all in units.
    place: vec4<f32>,
    // What it is: the colour in linear light, and how bright out of one.
    tint: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: LightingUniforms;
@group(0) @binding(1) var albedo_t: texture_2d<f32>;
@group(0) @binding(2) var normal_t: texture_2d<f32>;
@group(0) @binding(3) var depth_t: texture_2d<f32>;
@group(0) @binding(4) var<storage, read> lights: array<GpuLight>;
// How much of the light reaches a pixel: what the baked shadow map of a
// painted layer says, and one for a surface that says nothing.
@group(0) @binding(5) var shadow_t: texture_2d<f32>;

struct Varying {
    @builtin(position) position: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> Varying {
    // One oversized triangle: three vertices cover the whole window
    // (docs/architecture.md 8.6).
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(index & 2u) * 2.0 - 1.0;
    var out: Varying;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    return out;
}

/// Where a pixel of the picture is, in the world.
///
/// The inverse of the projection: the place on the screen holds
/// dy*k_depth + dz*k_height, and the depth holds dy*depth_a + dz*depth_b.
/// The two of them are two equations in the two things the depth cannot
/// say on its own (docs/architecture.md 7.1).
fn unproject(pixel: vec2<f32>, depth: f32) -> vec3<f32> {
    let a = -pixel.y / u.scale;
    let determinant = u.k_depth * u.depth_b - u.k_height * u.depth_a;
    let ahead = (a * u.depth_b - u.k_height * depth) / determinant;
    let up = (u.k_depth * depth - a * u.depth_a) / determinant;
    let right = pixel.x / u.scale;
    return vec3<f32>(u.camera.x + right, u.camera.y + ahead, u.camera_height + up);
}

/// How much of a light reaches a place, out of one.
///
/// The falloff is smooth, and it is nothing at the radius and beyond.
fn falloff(distance: f32, radius: f32) -> f32 {
    let t = clamp(1.0 - distance / max(radius, 1e-6), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

/// The way a surface faces, from the bytes the G-buffer holds.
fn the_normal(encoded: vec3<f32>) -> vec3<f32> {
    let decoded = encoded * 2.0 - vec3<f32>(1.0);
    let magnitude = max(length(decoded), 1e-6);
    // A surface whose normal is nothing at all faces up, the way the
    // ground that is not drawn does: a normal of zero is a mistake of the
    // data, and it is not a reason to light the picture with a number
    // that is not a number.
    return select(vec3<f32>(0.0, 0.0, 1.0), decoded / magnitude, magnitude > 1e-6);
}

@fragment
fn fs_main(v: Varying) -> @location(0) vec4<f32> {
    let size = vec2<i32>(u.size);
    // The texel the pixel is on. The position of a fragment is in pixels,
    // with the origin at the top left and the y growing down, which is the
    // row of the target; the x is the column.
    let texel = clamp(vec2<i32>(v.position.xy), vec2<i32>(0), size - vec2<i32>(1));
    let surface = textureLoad(albedo_t, texel, 0);
    if (surface.a < 0.004) {
        // Nothing was drawn here: there is no surface to light.
        return vec4<f32>(0.0, 0.0, 0.0, 0.0);
    }

    // The middle of the texel, in the space of the projection: the camera
    // is the bottom left corner of the picture, and the world ahead of it
    // is up the screen, which is the negative y.
    let pixel = vec2<f32>(f32(texel.x) + 0.5, f32(texel.y) + 0.5 - u.size.y);
    let depth = textureLoad(depth_t, texel, 0).r;
    let world = unproject(pixel, depth);
    let normal = the_normal(textureLoad(normal_t, texel, 0).rgb);

    // The shadow of the surface: a pixel of a painted layer may be in the
    // shadow of itself, and no light reaches it then. A tile says nothing
    // about its shadow, and the target is one for it.
    let shadow = clamp(textureLoad(shadow_t, texel, 0).r, 0.0, 1.0);

    // How much of the surface faces up: one for a ceiling, zero for a
    // floor, and half for a wall, which is the mix of the two tones of the
    // ambient (docs/fisch_ascii_preview.html, the `hh` of `shade`).
    let facing = clamp(normal.z * 0.5 + 0.5, 0.0, 1.0);
    var light = mix(u.ambient_ground.rgb, u.ambient.rgb, facing) * shadow;

    // The key light of the biome: a direction, no place and no falloff. A
    // scene that names none leaves the flag at zero, and the term is not
    // there at all.
    if (u.key_direction.w > 0.5) {
        let lambert = max(dot(normal, u.key_direction.xyz), 0.0);
        light += u.key_colour.rgb * u.key_colour.a * lambert * shadow;
    }

    for (var index = 0u; index < u.light_count; index = index + 1u) {
        let lamp = lights[index];
        let to_light = lamp.place.xyz - world;
        let distance = max(length(to_light), 1e-6);
        let lambert = max(dot(normal, to_light / distance), 0.0);
        let reached = falloff(distance, lamp.place.w) * lamp.tint.w * lambert;
        light += lamp.tint.rgb * reached * shadow;
    }
    return vec4<f32>(surface.rgb * light, surface.a);
}
