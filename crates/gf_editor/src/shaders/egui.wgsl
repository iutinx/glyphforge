struct ScreenUniforms {
    screen_size_points: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> screen: ScreenUniforms;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VertexIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: u32,
};

struct VertexOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color_linear: vec4<f32>,
};

fn srgb_channel_to_linear(c: f32) -> f32 {
    if (c <= 0.04045) {
        return c / 12.92;
    }
    return pow((c + 0.055) / 1.055, 2.4);
}

fn unpack_color32_to_linear(packed: u32) -> vec4<f32> {
    let r = f32((packed >>  0u) & 255u) / 255.0;
    let g = f32((packed >>  8u) & 255u) / 255.0;
    let b = f32((packed >> 16u) & 255u) / 255.0;
    let a = f32((packed >> 24u) & 255u) / 255.0;
    return vec4<f32>(
        srgb_channel_to_linear(r),
        srgb_channel_to_linear(g),
        srgb_channel_to_linear(b),
        a,
    );
}

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    var out: VertexOut;
    let ndc_x = 2.0 * in.pos.x / screen.screen_size_points.x - 1.0;
    let ndc_y = 1.0 - 2.0 * in.pos.y / screen.screen_size_points.y;
    out.clip_pos = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = in.uv;
    out.color_linear = unpack_color32_to_linear(in.color);
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let tex_linear = textureSample(tex, samp, in.uv);
    return in.color_linear * tex_linear;
}
