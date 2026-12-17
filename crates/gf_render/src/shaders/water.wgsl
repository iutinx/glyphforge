// The water pass: what is below the surface, shaded.
//
// The water is not a surface that is drawn and blended: the G-buffer is
// opaque, so a body of water is a post pass over it (ADR 0009, D5). The
// lighting has already run, and this pass takes the lit colour of a pixel
// and the place of the surface it shows, and shades what is under the
// water: the colour is absorbed toward the water's own over the path the
// ray travelled through it, and the visibility falls with that path.
//
// The place of the surface is the inverse of the projection, the formula
// of `gf_world::projection::Projection25::unproject_at` and of
// `lighting.wgsl`. The ray through a pixel runs forward and down, so the
// place where it crosses the surface of the water is **ahead** of the
// surface the pixel shows, and the mask is sampled there: the mask is on
// the ground, not on the screen.
//
// The pass writes two targets: the shaded colour (the lit target of the
// glyphize) and the visibility and the glint of the pixel, which the
// glyphize reads to fade the glyphs with the depth (docs/architecture.md
// 8.3, 8.4.2).

struct WaterUniforms {
    // How many pixels the picture is, wide and tall.
    size: vec2<f32>,
    // Where the camera is on the ground, in units.
    camera: vec2<f32>,
    // Where the tile (0, 0) of the water mask stands, in units.
    mask_origin: vec2<f32>,
    // How many tiles the water mask is wide and deep.
    mask_size: vec2<f32>,
    // The colour the water absorbs toward, in linear light. The fourth
    // number is not used.
    water_colour: vec4<f32>,
    // How many pixels a unit of the world is, with the zoom.
    scale: f32,
    // How much a step forward is on the screen, compared with a step to
    // the right.
    k_depth: f32,
    // How much a step up is on the screen.
    k_height: f32,
    // How much a step forward counts in the depth.
    depth_a: f32,
    // How much a step up counts in the depth.
    depth_b: f32,
    // How high the camera is, in units.
    camera_height: f32,
    // How high the surface of the water stands, in units.
    level: f32,
    // How much the water absorbs over a unit of path (the mockup's kA).
    absorption_k: f32,
    // How fast the visibility falls over a unit of path (the mockup's kV).
    visibility_k: f32,
    // Which material absorbs less than the rest; u32(-1) is none.
    exempt_material: u32,
    // How much of the absorption that material takes, out of one.
    exempt_factor: f32,
    padding: f32,
};

@group(0) @binding(0) var<uniform> u: WaterUniforms;
@group(0) @binding(1) var albedo_t: texture_2d<f32>;
@group(0) @binding(2) var depth_t: texture_2d<f32>;
@group(0) @binding(3) var material_t: texture_2d<u32>;
@group(0) @binding(4) var lit_t: texture_2d<f32>;
@group(0) @binding(5) var mask_t: texture_2d<f32>;

struct Varying {
    @builtin(position) position: vec4<f32>,
};

struct FragmentOutput {
    @location(0) colour: vec4<f32>,
    @location(1) visibility: vec2<f32>,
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
/// The same inverse as `lighting.wgsl`: the place on the screen holds
/// `dy*k_depth + dz*k_height`, and the depth holds `dy*depth_a +
/// dz*depth_b`. The two of them are two equations in the two things the
/// depth cannot say on its own (docs/architecture.md 7.1).
fn unproject(pixel: vec2<f32>, depth: f32) -> vec3<f32> {
    let a = -pixel.y / u.scale;
    let determinant = u.k_depth * u.depth_b - u.k_height * u.depth_a;
    let ahead = (a * u.depth_b - u.k_height * depth) / determinant;
    let up = (u.k_depth * depth - a * u.depth_a) / determinant;
    let right = pixel.x / u.scale;
    return vec3<f32>(u.camera.x + right, u.camera.y + ahead, u.camera_height + up);
}

/// The path a ray travels through the water to reach a surface at `z`.
///
/// `None` when the surface is at or above the level: there is no water
/// over it. The ray runs along `(k_height, -k_depth)`, so the way along
/// it is the drop divided by the depth part of that direction.
fn water_path(z: f32, level: f32) -> f32 {
    if (u.k_depth <= 1.0e-6 || z >= level) {
        return -1.0;
    }
    let ray = length(vec2<f32>(u.k_depth, u.k_height));
    return (level - z) * ray / u.k_depth;
}

@fragment
fn fs_main(v: Varying) -> FragmentOutput {
    let size = vec2<i32>(u.size);
    // The texel the pixel is on. The position of a fragment is in pixels,
    // with the origin at the top left and the y growing down, which is the
    // row of the target; the x is the column.
    let texel = clamp(vec2<i32>(v.position.xy), vec2<i32>(0), size - vec2<i32>(1));
    let lit = textureLoad(lit_t, texel, 0);

    // Nothing was drawn here, or nothing to shade: the lit colour goes
    // through, and the pixel is fully visible.
    var out: FragmentOutput;
    out.colour = lit;
    out.visibility = vec2<f32>(1.0, 0.0);

    let surface = textureLoad(albedo_t, texel, 0);
    if (surface.a < 0.004) {
        return out;
    }

    let pixel = vec2<f32>(f32(texel.x) + 0.5, f32(texel.y) + 0.5 - u.size.y);
    let depth = textureLoad(depth_t, texel, 0).r;
    let world = unproject(pixel, depth);
    let path = water_path(world.z, u.level);
    if (path <= 0.0) {
        return out;
    }

    // Underwater: absorb the colour toward the water's own, and fade the
    // visibility with the path. A material the settings exempt takes a
    // fraction of the absorption, so a fish stays readable at depth.
    //
    // The mask is sampled at the place of the surface the pixel shows,
    // not where the ray crosses the surface of the water: the mask marks
    // which tiles of the ground are water, so a surface is under the
    // water when the ground under it is the water. (The mockup tests the
    // crossing point, which is the same thing over a lake of many units
    // and is not over a lake of one-unit tiles.)
    let place = world.xy - u.mask_origin;
    let tile = vec2<i32>(floor(place));
    if (any(tile < vec2<i32>(0)) || any(tile >= vec2<i32>(u.mask_size))) {
        return out;
    }
    if (textureLoad(mask_t, tile, 0).r < 0.5) {
        return out;
    }

    let material = textureLoad(material_t, texel, 0).r;
    var exemption = 1.0;
    if (material == u.exempt_material) {
        exemption = u.exempt_factor;
    }
    let absorbed = (1.0 - exp(-u.absorption_k * path)) * exemption;
    out.colour = vec4<f32>(mix(lit.rgb, u.water_colour.rgb, absorbed), lit.a);
    out.visibility = vec2<f32>(exp(-u.visibility_k * path), 0.0);
    return out;
}
