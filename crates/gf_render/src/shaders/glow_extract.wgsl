// Glow source extraction: reads world_color, cells (GLOW flag + fx_param),
// and gbuffer.emissive into mip 0 of the glow pyramid.
// Prepended at runtime with `gf_cellgrid::cell::gpu_cell_wgsl()`.

struct GlowExtractUniforms {
    cell_px: vec2<u32>,
    grid: vec2<u32>,
    origin_px: vec2<i32>,
    full_size_px: vec2<u32>,
};

@group(0) @binding(0) var<uniform> G: GlowExtractUniforms;
@group(0) @binding(1) var<storage, read> cells: array<Cell>;
@group(0) @binding(2) var world_color: texture_2d<f32>;
@group(0) @binding(3) var emissive_tex: texture_2d<f32>;
@group(0) @binding(4) var linear_samp: sampler;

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

const FLAG_GLOW: u32 = 2u;

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let world_rgb = textureSampleLevel(world_color, linear_samp, in.uv, 0.0).rgb;
    let emissive_rgb = textureSampleLevel(emissive_tex, linear_samp, in.uv, 0.0).rgb;

    let full_px = vec2<i32>(in.uv * vec2<f32>(G.full_size_px)) - G.origin_px;
    var cell_glow = 0.0;
    if (full_px.x >= 0 && full_px.y >= 0 && G.cell_px.x > 0u && G.cell_px.y > 0u) {
        let cell_xy = vec2<u32>(full_px) / G.cell_px;
        if (cell_xy.x < G.grid.x && cell_xy.y < G.grid.y) {
            let cell = cells[cell_xy.y * G.grid.x + cell_xy.x];
            if ((cell.flags & FLAG_GLOW) != 0u) {
                let param = (cell.flags >> 8u) & 255u;
                cell_glow = select(f32(param) / 255.0, 1.0, param == 0u);
            }
        }
    }

    let out_rgb = world_rgb * cell_glow + emissive_rgb;
    return vec4<f32>(out_rgb, 1.0);
}
