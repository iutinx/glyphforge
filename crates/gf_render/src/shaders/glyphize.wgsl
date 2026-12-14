// Glyphize compute shader (docs/architecture.md 9.1–9.6).
// `struct Cell` is prepended by `gf_cellgrid::cell::gpu_cell_wgsl()`.

struct GlyphizeUniforms {
    cols: u32,
    rows: u32,
    tex_w: u32,
    tex_h: u32,
    cell_w: u32,
    cell_h: u32,
    sample_stride: u32,
    material_count: u32,
    luma_curve: f32,
    edge_threshold: f32,
    edge_weight_luma: f32,
    edge_weight_material: f32,
    edge_weight_depth: f32,
    hysteresis: f32,
    motion_luma_threshold: f32,
    motion_depth_threshold: f32,
    dither_strength: f32,
    world_origin_x: f32,
    world_origin_y: f32,
    flags: u32,
    time_secs: f32,
    palette_len: u32,
    _pad_m5g: vec2<u32>,
    palette: array<vec4<f32>, 32>,
};

struct GpuMaterial {
    ramp: array<u32, 32>,
    edge_glyphs: array<u32, 8>,
    candidates: array<u32, 64>,
    ramp_len: u32,
    edge_len: u32,
    candidate_len: u32,
    mode: u32,
    edge_overlay: u32,
    fg_kind: u32,
    bg_kind: u32,
    glow: f32,
    fg_param: vec4<f32>,
    bg_param: vec4<f32>,
    weights: vec4<f32>,
    animation: vec4<f32>,
};

struct GpuGlyphDesc {
    words: array<u32, 12>,
};

struct GpuCellHistory {
    prev_luma: f32,
    prev_depth: f32,
    prev_material: u32,
    prev_score: f32,
};

@group(0) @binding(0) var<uniform> u: GlyphizeUniforms;
@group(0) @binding(1) var lit_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: texture_2d<f32>;
@group(0) @binding(3) var material_tex: texture_2d<u32>;
@group(0) @binding(4) var emissive_tex: texture_2d<f32>;
@group(0) @binding(5) var<storage, read> materials: array<GpuMaterial>;
@group(0) @binding(6) var<storage, read> descriptors: array<GpuGlyphDesc>;
@group(0) @binding(7) var<storage, read_write> cells_out: array<Cell>;
@group(0) @binding(8) var<storage, read> cells_prev: array<Cell>;
@group(0) @binding(9) var<storage, read_write> history_out: array<GpuCellHistory>;
@group(0) @binding(10) var<storage, read> history_prev: array<GpuCellHistory>;

fn luminance(rgb: vec3<f32>) -> f32 {
    return 0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b;
}

fn linear_to_srgb_channel(v_in: f32) -> u32 {
    let v = clamp(v_in, 0.0, 1.0);
    var encoded: f32;
    if (v <= 0.0031308) {
        encoded = v * 12.92;
    } else {
        encoded = 1.055 * pow(v, 1.0 / 2.4) - 0.055;
    }
    return u32(clamp(round(encoded * 255.0), 0.0, 255.0));
}

fn pack_rgba8(r: u32, g: u32, b: u32, a: u32) -> u32 {
    return (r & 0xffu) | ((g & 0xffu) << 8u) | ((b & 0xffu) << 16u) | ((a & 0xffu) << 24u);
}

fn srgb_to_linear_channel(v: f32) -> f32 {
    if (v <= 0.04045) {
        return v / 12.92;
    }
    return pow((v + 0.055) / 1.055, 2.4);
}

fn quantize_linear(rgb: vec3<f32>) -> vec3<f32> {
    if (u.palette_len == 0u) {
        return rgb;
    }
    let count = min(u.palette_len, 32u);
    var best = u.palette[0].rgb;
    let d0 = rgb - best;
    var best_d2 = dot(d0, d0);
    for (var i = 1u; i < count; i += 1u) {
        let cand = u.palette[i].rgb;
        let d = rgb - cand;
        let d2 = dot(d, d);
        if (d2 < best_d2) {
            best_d2 = d2;
            best = cand;
        }
    }
    return best;
}

fn quantize_srgb_param(p: vec4<f32>) -> u32 {
    if (u.palette_len == 0u || p.w <= 0.0) {
        return pack_rgba8(
            u32(round(p.x * 255.0)),
            u32(round(p.y * 255.0)),
            u32(round(p.z * 255.0)),
            u32(round(p.w * 255.0)),
        );
    }
    let lin = vec3<f32>(
        srgb_to_linear_channel(p.x),
        srgb_to_linear_channel(p.y),
        srgb_to_linear_channel(p.z),
    );
    let q = quantize_linear(lin);
    let a = u32(round(p.w * 255.0));
    return pack_rgba8(
        linear_to_srgb_channel(q.r),
        linear_to_srgb_channel(q.g),
        linear_to_srgb_channel(q.b),
        a,
    );
}

fn linear_to_packed_srgb(rgb: vec3<f32>, a: u32) -> u32 {
    return pack_rgba8(
        linear_to_srgb_channel(rgb.r),
        linear_to_srgb_channel(rgb.g),
        linear_to_srgb_channel(rgb.b),
        a,
    );
}

const PI: f32 = 3.14159265358979323846;
const FRAC_PI_2: f32 = 1.57079632679489661923;

fn bayer_4x4(cx: u32, cy: u32) -> f32 {
    let bayer = array<f32, 16>(
         0.0 / 16.0,  8.0 / 16.0,  2.0 / 16.0, 10.0 / 16.0,
        12.0 / 16.0,  4.0 / 16.0, 14.0 / 16.0,  6.0 / 16.0,
         3.0 / 16.0, 11.0 / 16.0,  1.0 / 16.0,  9.0 / 16.0,
        15.0 / 16.0,  7.0 / 16.0, 13.0 / 16.0,  5.0 / 16.0,
    );
    let wx = i32(floor(u.world_origin_x / f32(u.cell_w))) + i32(cx);
    let wy = i32(floor(u.world_origin_y / f32(u.cell_h))) + i32(cy);
    let bx = u32(((wx % 4) + 4) % 4);
    let by = u32(((wy % 4) + 4) % 4);
    return bayer[by * 4u + bx] - 0.5;
}

struct GlyphChoice {
    glyph: u32,
    score: f32,
};

fn select_ramp(mat: GpuMaterial, luma_adj: f32, use_prev: bool, prev_glyph: u32) -> GlyphChoice {
    if (mat.ramp_len == 0u) {
        return GlyphChoice(0u, 0.0);
    }
    let last = mat.ramp_len - 1u;
    if (last == 0u) {
        return GlyphChoice(mat.ramp[0], 0.0);
    }
    let scaled = luma_adj * f32(last);
    let idx = u32(clamp(floor(scaled + 0.5), 0.0, f32(last)));
    let best_glyph = mat.ramp[idx];

    if (use_prev) {
        let eff_hyst = u.hysteresis * clamp(mat.animation.z, 0.0, 1.0);
        for (var i = 0u; i < mat.ramp_len; i += 1u) {
            if (mat.ramp[i] == prev_glyph) {
                let prev_center = f32(i) / f32(last);
                let margin = (0.5 + eff_hyst) / f32(last);
                if (abs(luma_adj - prev_center) <= margin) {
                    return GlyphChoice(prev_glyph, abs(luma_adj - prev_center));
                }
                break;
            }
        }
    }

    let best_center = f32(idx) / f32(last);
    return GlyphChoice(best_glyph, abs(luma_adj - best_center));
}

fn select_edge_glyph(mat: GpuMaterial, edge_dir_x: f32, edge_dir_y: f32) -> u32 {
    let n = mat.edge_len;
    if (n == 0u) {
        return 0u;
    }
    let tx = -edge_dir_y;
    let ty = edge_dir_x;
    var angle = atan2(ty, tx);
    if (angle < 0.0) {
        angle += PI;
    }
    var shifted = angle - FRAC_PI_2 + PI / 8.0;
    shifted = shifted - floor(shifted / PI) * PI;
    let bucket = u32(floor((shifted / PI) * f32(n))) % n;
    return mat.edge_glyphs[bucket];
}

fn score_candidate(
    glyph_idx: u32,
    mat: GpuMaterial,
    avg_luma: f32,
    luma_g: vec2<f32>,
    luma_grad: f32,
    grid_luma: ptr<function, array<f32, 32>>,
) -> f32 {
    let desc = descriptors[glyph_idx];
    let w8 = desc.words[8];
    let desc_mean = f32(w8 & 0xffu) / 255.0;
    let mean_diff = avg_luma - desc_mean;
    let mean_err = mean_diff * mean_diff;

    var shape_sum = 0.0;
    for (var i = 0u; i < 32u; i += 1u) {
        let word = desc.words[i >> 2u];
        let shift = (i & 3u) * 8u;
        let cov = f32((word >> shift) & 0xffu) / 255.0;
        let diff = (*grid_luma)[i] - cov;
        shape_sum += diff * diff;
    }
    let shape_err = shape_sum * (1.0 / 32.0);

    let ox_u = (w8 >> 8u) & 0xffu;
    let oy_u = (w8 >> 16u) & 0xffu;
    let ox = f32(select(i32(ox_u), i32(ox_u) - 256, ox_u >= 128u));
    let oy = f32(select(i32(oy_u), i32(oy_u) - 256, oy_u >= 128u));
    let olen = length(vec2<f32>(ox, oy));

    var edge_err = 0.0;
    if (luma_grad > 1e-4 && olen > 1e-4) {
        let g_n = luma_g / luma_grad;
        let o_n = vec2<f32>(ox, oy) / olen;
        let dot_v = clamp(abs(dot(g_n, o_n)), 0.0, 1.0);
        edge_err = 1.0 - dot_v;
    }

    return mat.weights.x * mean_err + mat.weights.y * shape_err + mat.weights.z * edge_err;
}

fn select_shape_match(
    mat: GpuMaterial,
    avg_luma: f32,
    luma_adj: f32,
    luma_g: vec2<f32>,
    luma_grad: f32,
    grid_luma: ptr<function, array<f32, 32>>,
    use_prev: bool,
    prev_glyph: u32,
) -> GlyphChoice {
    if (mat.candidate_len == 0u) {
        return select_ramp(mat, luma_adj, use_prev, prev_glyph);
    }
    var best_glyph = mat.candidates[0];
    var best_score = 1e30;
    var prev_score = 1e30;
    var has_prev = false;
    for (var i = 0u; i < mat.candidate_len; i += 1u) {
        let glyph_idx = mat.candidates[i];
        let score = score_candidate(glyph_idx, mat, avg_luma, luma_g, luma_grad, grid_luma);
        if (score < best_score || (score == best_score && glyph_idx < best_glyph)) {
            best_score = score;
            best_glyph = glyph_idx;
        }
        if (use_prev && glyph_idx == prev_glyph) {
            prev_score = score;
            has_prev = true;
        }
    }
    let eff_hyst = u.hysteresis * clamp(mat.animation.z, 0.0, 1.0);
    if (has_prev && (prev_score - best_score) <= eff_hyst) {
        return GlyphChoice(prev_glyph, prev_score);
    }
    return GlyphChoice(best_glyph, best_score);
}

fn grid_gradient(grid: ptr<function, array<f32, 32>>) -> vec2<f32> {
    var sum_dx = 0.0;
    var sum_dy = 0.0;
    for (var y = 0u; y < 8u; y += 1u) {
        let y_prev = select(0u, y - 1u, y > 0u);
        let y_next = min(y + 1u, 7u);
        for (var x = 0u; x < 4u; x += 1u) {
            let x_prev = select(0u, x - 1u, x > 0u);
            let x_next = min(x + 1u, 3u);
            let dx = (*grid)[y * 4u + x_next] - (*grid)[y * 4u + x_prev];
            let dy = (*grid)[y_next * 4u + x] - (*grid)[y_prev * 4u + x];
            sum_dx += select(dx, dx * 0.5, x > 0u && x < 3u);
            sum_dy += select(dy, dy * 0.5, y > 0u && y < 7u);
        }
    }
    return vec2<f32>(sum_dx, sum_dy) * (1.0 / 32.0);
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= u.cols || gid.y >= u.rows) {
        return;
    }
    let cell_idx = gid.y * u.cols + gid.x;
    let stride = max(u.sample_stride, 1u);
    let x0 = gid.x * u.cell_w;
    let y0 = gid.y * u.cell_h;

    var color_sum = vec3<f32>(0.0, 0.0, 0.0);
    var emissive_sum = vec3<f32>(0.0, 0.0, 0.0);
    var depth_sum = 0.0;
    var depth_min = 1e30;
    var depth_max = -1e30;
    var count = 0u;

    var grid_sum: array<f32, 32>;
    var grid_depth_sum: array<f32, 32>;
    var grid_count: array<u32, 32>;
    for (var i = 0u; i < 32u; i += 1u) {
        grid_sum[i] = 0.0;
        grid_depth_sum[i] = 0.0;
        grid_count[i] = 0u;
    }

    // Track up to 8 distinct material IDs per cell for dominant material mode.
    var mat_ids = array<u32, 8>(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u);
    var mat_weights = array<u32, 8>(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u);
    var mat_raw_counts = array<u32, 8>(0u, 0u, 0u, 0u, 0u, 0u, 0u, 0u);
    var mat_used = 0u;

    let center_x_min = u.cell_w / 4u;
    let center_x_max = (u.cell_w * 3u) / 4u;
    let center_y_min = u.cell_h / 4u;
    let center_y_max = (u.cell_h * 3u) / 4u;

    for (var ly = 0u; ly < u.cell_h; ly += stride) {
        let py = y0 + ly;
        if (py >= u.tex_h) {
            continue;
        }
        let gy = min((ly * 8u) / u.cell_h, 7u);
        for (var lx = 0u; lx < u.cell_w; lx += stride) {
            let px = x0 + lx;
            if (px >= u.tex_w) {
                continue;
            }
            let coord = vec2<i32>(i32(px), i32(py));
            let lit = max(textureLoad(lit_tex, coord, 0).rgb, vec3<f32>(0.0));
            let em = max(textureLoad(emissive_tex, coord, 0).rgb, vec3<f32>(0.0));
            let luma = clamp(luminance(lit), 0.0, 1.0);
            let d = textureLoad(depth_tex, coord, 0).r;
            let m = textureLoad(material_tex, coord, 0).r;

            color_sum += lit;
            emissive_sum += em;
            depth_sum += d;
            depth_min = min(depth_min, d);
            depth_max = max(depth_max, d);

            let gx = min((lx * 4u) / u.cell_w, 3u);
            let g_idx = gy * 4u + gx;
            grid_sum[g_idx] += luma;
            grid_depth_sum[g_idx] += d;
            grid_count[g_idx] += 1u;

            let is_center = lx >= center_x_min && lx < center_x_max && ly >= center_y_min && ly < center_y_max;
            let w = select(1u, 2u, is_center);

            var found = false;
            for (var k = 0u; k < mat_used; k += 1u) {
                if (mat_ids[k] == m) {
                    mat_weights[k] += w;
                    mat_raw_counts[k] += 1u;
                    found = true;
                    break;
                }
            }
            if (!found && mat_used < 8u) {
                mat_ids[mat_used] = m;
                mat_weights[mat_used] = w;
                mat_raw_counts[mat_used] = 1u;
                mat_used += 1u;
            }
            count += 1u;
        }
    }

    let inv_count = select(0.0, 1.0 / f32(count), count > 0u);
    let avg_color = color_sum * inv_count;
    let avg_luma = clamp(luminance(avg_color), 0.0, 1.0);
    let avg_depth = depth_sum * inv_count;
    let emissive_avg = emissive_sum * inv_count;

    var dom_mat = 0u;
    var best_w = 0u;
    var dom_raw = 0u;
    for (var k = 0u; k < mat_used; k += 1u) {
        let w = mat_weights[k];
        let id = mat_ids[k];
        if (w > best_w || (w == best_w && id < dom_mat)) {
            best_w = w;
            dom_mat = id;
            dom_raw = mat_raw_counts[k];
        }
    }

    let non_dom = select(0u, count - dom_raw, count >= dom_raw);
    let material_edge_fraction = f32(non_dom) * inv_count;
    let depth_span = select(0.0, max(depth_max - depth_min, 0.0), count > 0u);

    var grid_luma: array<f32, 32>;
    var grid_depth: array<f32, 32>;
    for (var i = 0u; i < 32u; i += 1u) {
        if (grid_count[i] > 0u) {
            let inv_g = 1.0 / f32(grid_count[i]);
            grid_luma[i] = grid_sum[i] * inv_g;
            grid_depth[i] = grid_depth_sum[i] * inv_g;
        } else {
            grid_luma[i] = avg_luma;
            grid_depth[i] = avg_depth;
        }
    }

    let luma_g = grid_gradient(&grid_luma);
    let depth_g = grid_gradient(&grid_depth);
    let luma_grad = length(luma_g);
    let edge_dir = luma_g * u.edge_weight_luma + depth_g * u.edge_weight_depth;
    let edge_strength = u.edge_weight_luma * luma_grad
        + u.edge_weight_material * material_edge_fraction
        + u.edge_weight_depth * depth_span;

    // Slot 0 is the built-in magenta '?' placeholder; out-of-range IDs also fall back to slot 0.
    let mat_slot = select(0u, dom_mat, dom_mat < u.material_count);
    let mat = materials[mat_slot];

    let base_rgb = clamp(avg_color, vec3<f32>(0.0), vec3<f32>(1.0));
    var fg: u32;
    if (mat.fg_kind == 1u) {
        fg = quantize_srgb_param(mat.fg_param);
    } else {
        let boosted = base_rgb * mat.fg_param.x;
        let lum = luminance(boosted);
        let sat = clamp(vec3<f32>(lum) + (boosted - vec3<f32>(lum)) * mat.fg_param.y, vec3<f32>(0.0), vec3<f32>(1.0));
        fg = linear_to_packed_srgb(quantize_linear(sat), 255u);
    }

    var bg: u32;
    if (mat.bg_kind == 1u) {
        bg = quantize_srgb_param(mat.bg_param);
    } else if (mat.bg_kind == 2u) {
        bg = 0u;
    } else {
        let darkened = base_rgb * clamp(mat.bg_param.x, 0.0, 1.0);
        bg = linear_to_packed_srgb(quantize_linear(darkened), 255u);
    }

    let emissive_luma = luminance(emissive_avg);
    var glow_val = 0.0;
    if (emissive_luma > 0.0 || mat.glow > 0.0) {
        glow_val = clamp(mat.glow + emissive_luma, 0.0, 1.0);
    }
    var cell_flags = 0u;
    if (dom_mat < u.material_count && glow_val > 0.0) {
        let param = u32(clamp(floor(glow_val * 255.0 + 0.5), 0.0, 255.0));
        cell_flags = 2u | (param << 8u);
    }

    let animated = mat.animation.y > 0.00001 && abs(mat.animation.x) > 0.00001;
    let reset_history = (u.flags & 2u) != 0u;
    let use_prev = !reset_history && dom_mat < u.material_count;
    let prev_c = cells_prev[cell_idx];
    let prev_h = history_prev[cell_idx];

    if (!animated && use_prev) {
        let luma_delta = abs(avg_luma - prev_h.prev_luma);
        let depth_delta = abs(avg_depth - prev_h.prev_depth);
        if (luma_delta < u.motion_luma_threshold
            && depth_delta < u.motion_depth_threshold
            && dom_mat == prev_h.prev_material)
        {
            cells_out[cell_idx] = Cell(prev_c.glyph, fg, bg, cell_flags);
            history_out[cell_idx] = GpuCellHistory(avg_luma, avg_depth, dom_mat, prev_h.prev_score);
            return;
        }
    }

    let dither = bayer_4x4(gid.x, gid.y) * u.dither_strength;
    var shimmer = 0.0;
    if (animated) {
        shimmer = sin(f32(gid.x) * 0.73 + f32(gid.y) * 1.37 + u.time_secs * mat.animation.x) * mat.animation.y;
    }
    let luma_adj = clamp(pow(avg_luma, u.luma_curve) + dither + shimmer, 0.0, 1.0);
    var choice: GlyphChoice;
    if (mat.mode == 2u) {
        choice = select_shape_match(
            mat,
            avg_luma,
            luma_adj,
            luma_g,
            luma_grad,
            &grid_luma,
            use_prev,
            prev_c.glyph,
        );
    } else if (mat.mode == 1u && edge_strength > u.edge_threshold && mat.edge_len > 0u) {
        choice = GlyphChoice(select_edge_glyph(mat, edge_dir.x, edge_dir.y), 0.0);
    } else {
        choice = select_ramp(mat, luma_adj, use_prev, prev_c.glyph);
    }

    let global_edge = (u.flags & 1u) != 0u;
    if ((mat.edge_overlay != 0u || global_edge) && edge_strength > u.edge_threshold && mat.edge_len > 0u) {
        choice = GlyphChoice(select_edge_glyph(mat, edge_dir.x, edge_dir.y), 0.0);
    }

    cells_out[cell_idx] = Cell(choice.glyph, fg, bg, cell_flags);
    history_out[cell_idx] = GpuCellHistory(avg_luma, avg_depth, dom_mat, choice.score);
}
