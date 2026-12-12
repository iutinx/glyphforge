// Dual-filter downsample and additive tent upsample for the glow mip chain.

struct BlurUniforms {
    texel_size: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> B: BlurUniforms;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var linear_samp: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = f32((vid << 1u) & 2u) * 2.0 - 1.0;
    let y = f32(vid & 2u) * 2.0 - 1.0;
    var out: VsOut;
    out.pos = vec4<f32>(x, -y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (y + 1.0) * 0.5);
    return out;
}

@fragment
fn fs_downsample(in: VsOut) -> @location(0) vec4<f32> {
    let d = B.texel_size;
    var sum = textureSampleLevel(src_tex, linear_samp, in.uv, 0.0).rgb * 0.25;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(-d.x, -d.y), 0.0).rgb * 0.125;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>( d.x, -d.y), 0.0).rgb * 0.125;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(-d.x,  d.y), 0.0).rgb * 0.125;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>( d.x,  d.y), 0.0).rgb * 0.125;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(-d.x * 2.0, 0.0), 0.0).rgb * 0.0625;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>( d.x * 2.0, 0.0), 0.0).rgb * 0.0625;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(0.0, -d.y * 2.0), 0.0).rgb * 0.0625;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(0.0,  d.y * 2.0), 0.0).rgb * 0.0625;
    return vec4<f32>(sum, 1.0);
}

@fragment
fn fs_upsample(in: VsOut) -> @location(0) vec4<f32> {
    let d = B.texel_size * 1.5;
    var sum = textureSampleLevel(src_tex, linear_samp, in.uv, 0.0).rgb * 0.25;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(-d.x, -d.y), 0.0).rgb * 0.0625;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>( d.x, -d.y), 0.0).rgb * 0.0625;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(-d.x,  d.y), 0.0).rgb * 0.0625;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>( d.x,  d.y), 0.0).rgb * 0.0625;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(-d.x, 0.0), 0.0).rgb * 0.125;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>( d.x, 0.0), 0.0).rgb * 0.125;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(0.0, -d.y), 0.0).rgb * 0.125;
    sum += textureSampleLevel(src_tex, linear_samp, in.uv + vec2<f32>(0.0,  d.y), 0.0).rgb * 0.125;
    return vec4<f32>(sum * 0.5, 1.0);
}
