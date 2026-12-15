// The debug view of the G-buffer: one target of it, shown as it is.
//
// The pass samples a target of the G-buffer and puts it on the screen
// the way it is stored (docs/architecture.md 8.3). The colour of the
// surfaces is shown as it was authored; the normal, as the normal map
// it is stored as; the depth, as a grey from near to far; and the
// material, as one colour per material, so that a boundary between two
// materials is a boundary between two colours.
//
// A target of whole numbers (the material) is not sampled: its texels
// are read. The two of them are the two fragment stages of this file,
// and the pipeline the pass builds picks the one that fits.

struct ViewUniforms {
    // Which way the target is shown: 0 the colour, 1 the normal, 2 the
    // depth, 3 the material (the other fragment stage), 4 the lit world.
    mode: u32,
    // The depth that reads as white.
    scale: f32,
    // How bright the lit world is before the tone map.
    exposure: f32,
    padding: f32,
};

@group(0) @binding(0) var<uniform> u: ViewUniforms;
@group(0) @binding(1) var source_f: texture_2d<f32>;
@group(0) @binding(2) var source_samp: sampler;
@group(1) @binding(0) var source_u: texture_2d<u32>;

struct Varying {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> Varying {
    // One oversized triangle: three vertices cover the whole window
    // (docs/architecture.md 8.6).
    let x = f32((index << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(index & 2u) * 2.0 - 1.0;

    var out: Varying;
    out.position = vec4<f32>(x, y, 0.0, 1.0);
    // The texel the pixel shows. The first row of a target is the top
    // of the picture, and the clip y grows up, so the two run against
    // each other.
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

/// An sRGB colour as linear light.
///
/// The target of the window is sRGB, and it encodes on the way out, so a
/// value the pass wants shown as it is stored has to be given to it as
/// linear light. The same transfer function the other passes use.
fn srgb_to_linear(value: vec3<f32>) -> vec3<f32> {
    let low = value / 12.92;
    let high = pow((value + 0.055) / 1.055, vec3<f32>(2.4));
    return select(low, high, value > vec3<f32>(0.04045));
}

/// The colour a material is shown as.
///
/// A material's number decides the colour, so that the same material is
/// the same colour everywhere in the picture, and two materials next to
/// each other are two colours next to each other.
fn material_colour(id: u32) -> vec3<f32> {
    let h = fract(f32(id) * 0.61803398875);
    return vec3<f32>(fract(h * 3.0), fract(h * 5.0), fract(h * 7.0));
}

@fragment
fn fs_float(v: Varying) -> @location(0) vec4<f32> {
    let raw = textureSample(source_f, source_samp, v.uv);
    if (u.mode == 4u || u.mode == 5u) {
        // The lit world: HDR, so it is brought down to the screen with a
        // tone map. The target is linear light and the window is sRGB, so
        // what goes into the surface is encoded on the way out.
        let hdr = max(raw.rgb * u.exposure, vec3<f32>(0.0));
        return vec4<f32>(vec3<f32>(1.0) - exp(-hdr), raw.a);
    }
    if (u.mode == 2u) {
        // The depth: near is dark, far is light.
        let depth = clamp(raw.x / u.scale, 0.0, 1.0);
        return vec4<f32>(vec3<f32>(depth), 1.0);
    }
    if (u.mode == 1u) {
        // The normal: the stored bytes of it, shown as they are stored.
        return vec4<f32>(srgb_to_linear(raw.rgb), raw.a);
    }
    if (u.mode == 6u) {
        // The shadow: white is the light, and black is the shadow of a
        // painted layer.
        return vec4<f32>(vec3<f32>(raw.r), 1.0);
    }
    // The colour of the surfaces. The target is sRGB, so what comes out
    // of the sample is linear light, and what goes into the surface is
    // encoded back the way it was authored.
    return raw;
}

@fragment
fn fs_whole(v: Varying) -> @location(0) vec4<f32> {
    // The texel the pixel is on: the values are read, not sampled.
    let size = vec2<i32>(textureDimensions(source_u));
    let texel = clamp(vec2<i32>(v.uv * vec2<f32>(size)), vec2<i32>(0), size - vec2<i32>(1));
    let id = textureLoad(source_u, texel, 0).r;
    return vec4<f32>(material_colour(id), 1.0);
}
