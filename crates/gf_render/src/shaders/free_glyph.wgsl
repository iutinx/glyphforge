// Instanced sub-cell free glyph rendering for particles and sparkles.

struct FreeGlyphUniforms {
    viewport_px: vec2<f32>,
    origin_offset_px: vec2<f32>,
    atlas_cols: u32,
    _pad0: u32,
    atlas_cell_px: vec2<u32>,
};

struct GpuFreeGlyph {
    pos_px: vec2<f32>,
    size_px: vec2<f32>,
    glyph: u32,
    fg: u32,
    glow: f32,
    _pad: u32,
};

@group(0) @binding(0) var<uniform> U: FreeGlyphUniforms;
@group(0) @binding(1) var<storage, read> instances: array<GpuFreeGlyph>;
@group(0) @binding(2) var atlas: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) glyph: u32,
    @location(2) @interpolate(flat) fg: u32,
    @location(3) @interpolate(flat) glow: f32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> VsOut {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let corner = corners[vid % 6u];
    let inst = instances[iid];
    let px = inst.pos_px + corner * inst.size_px + U.origin_offset_px;
    let ndc_x = (px.x / max(U.viewport_px.x, 1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (px.y / max(U.viewport_px.y, 1.0)) * 2.0;

    var out: VsOut;
    out.pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = corner;
    out.glyph = inst.glyph;
    out.fg = inst.fg;
    out.glow = inst.glow;
    return out;
}

fn unpack_rgba8(c: u32) -> vec4<f32> {
    return vec4<f32>(
        f32((c >> 0u) & 255u),
        f32((c >> 8u) & 255u),
        f32((c >> 16u) & 255u),
        f32((c >> 24u) & 255u),
    ) / 255.0;
}

fn srgb_to_linear(value: vec3<f32>) -> vec3<f32> {
    let low = value / 12.92;
    let high = pow((value + 0.055) / 1.055, vec3<f32>(2.4));
    return select(low, high, value > vec3<f32>(0.04045));
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let gx = in.glyph % max(U.atlas_cols, 1u);
    let gy = in.glyph / max(U.atlas_cols, 1u);
    let local = min(
        vec2<u32>(in.uv * vec2<f32>(U.atlas_cell_px)),
        U.atlas_cell_px - vec2<u32>(1u, 1u),
    );
    let texel = vec2<i32>(vec2<u32>(gx, gy) * U.atlas_cell_px + local);
    let cov = textureLoad(atlas, texel, 0).r;
    if (cov <= 0.001) {
        discard;
    }
    let fg = unpack_rgba8(in.fg);
    let linear_rgb = srgb_to_linear(fg.rgb) * (1.0 + max(in.glow, 0.0));
    return vec4<f32>(linear_rgb, fg.a * cov);
}
