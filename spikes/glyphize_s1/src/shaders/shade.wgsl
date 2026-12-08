// The shading pass of the spike: the G-buffer is lit here.
//
// The scene pass writes what the world is made of — the colour of it,
// the normal of it, how far away it is and what glows — and this pass
// turns that into the light of the world (architecture.md 8.3, 8.9).
//
// The normal comes back out of the G-buffer before it is used, so this
// is also the pass that shows what the packing of a normal costs.

struct Shade {
    // Whether the normal is packed octahedrally.
    octahedral: u32,
    _padding0: u32,
    _padding1: u32,
    _padding2: u32,
    // The direction of the sun.
    sun: vec3<f32>,
    // How much of the sky reaches everything.
    ambient: f32,
};

@group(0) @binding(0) var<uniform> shade: Shade;
@group(0) @binding(1) var albedo: texture_2d<f32>;
@group(0) @binding(2) var normal: texture_2d<f32>;
@group(0) @binding(3) var emissive: texture_2d<f32>;

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    // One oversized triangle: three vertices cover the picture.
    let x = f32(i32(index) / 2) * 4.0 - 1.0;
    let y = f32(i32(index) & 1) * 4.0 - 1.0;
    return vec4<f32>(x, y, 0.0, 1.0);
}

// A normal, packed into two numbers, and back again.
fn decode_octahedral(e: vec2<f32>) -> vec3<f32> {
    let f = e * 2.0 - 1.0;
    var n = vec3<f32>(f.x, f.y, 1.0 - abs(f.x) - abs(f.y));
    let t = clamp(-n.z, 0.0, 1.0);
    n.x += select(t, -t, n.x >= 0.0);
    n.y += select(t, -t, n.y >= 0.0);
    return normalize(n);
}

// The normal of a pixel, as the G-buffer holds it.
fn decode_normal(texel: vec2<i32>) -> vec3<f32> {
    if (shade.octahedral != 0u) {
        return decode_octahedral(textureLoad(normal, texel, 0).xy);
    }
    return normalize(textureLoad(normal, texel, 0).xyz * 2.0 - 1.0);
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let texel = vec2<i32>(frag.xy);
    let base = textureLoad(albedo, texel, 0).rgb;
    let glow = textureLoad(emissive, texel, 0).rgb;
    let facing = max(dot(decode_normal(texel), shade.sun), 0.0);
    let lit = base * (shade.ambient + 0.80 * facing) + glow;
    return vec4<f32>(lit, 1.0);
}
