#![allow(clippy::cast_precision_loss, clippy::similar_names)]

//! CPU reference glyphizer (docs/architecture.md 9.7).
//!
//! Turns a G-buffer (`lit`, `depth`, `material`, `emissive`) into a
//! [`CellBuffer`] using [`ResolvedGlyphMaterial`] rules and baked
//! [`GlyphDesc`] shape descriptors.
//!
//! This is the test oracle for the GPU compute shader (`gf_render::glyphize`):
//! the constants, tie-break rules, colour conversions, and temporal stability
//! logic are mirrored bit-for-bit in WGSL.

use bytemuck::{Pod, Zeroable};
use gf_core::dmath;

use crate::buffer::CellBuffer;
use crate::cell::{Cell, CellFlags};
use crate::color::{Rgba8, linear_to_srgb};
use crate::desc::{COVERAGE_HEIGHT, COVERAGE_SAMPLES, COVERAGE_WIDTH, GlyphDesc};
use crate::material::{BgRule, FgRule, GlyphMode, ResolvedGlyphMaterial};

/// Settings controlling the glyphize pass (spikes S1e, S2, S8).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphizeSettings {
    /// Fallback selection mode if a material does not override it.
    pub default_mode: GlyphMode,
    /// Global edge overlay switch (S1d/S1e): draws edges over any mode.
    pub global_edge_overlay: bool,
    /// Power curve applied to cell luma before ramp indexing (default `1.0`).
    pub luma_curve: f32,
    /// Edge strength threshold above which edge glyphs trigger (default `0.08`).
    pub edge_threshold: f32,
    /// Weight of the luma gradient in `edge_strength` (default `1.0`).
    pub edge_weight_luma: f32,
    /// Weight of material boundaries in `edge_strength` (default `0.35`).
    pub edge_weight_material: f32,
    /// Weight of depth discontinuities in `edge_strength` (default `0.6`).
    pub edge_weight_depth: f32,
    /// Score hysteresis threshold to suppress glyph shimmer (default `0.15`, S8).
    pub hysteresis: f32,
    /// Per-cell luma delta below which motion gating keeps the previous glyph.
    pub motion_luma_threshold: f32,
    /// Per-cell depth delta below which motion gating keeps the previous glyph.
    pub motion_depth_threshold: f32,
    /// Pixel sampling stride within a cell block (`1` = every pixel, `3` = sparse S2).
    pub sample_stride: u32,
    /// Ordered dithering amplitude applied to luma before ramp selection (`0.0` = off).
    pub dither_strength: f32,
    /// World-space pixel origin for world-anchored dithering.
    pub world_origin_px: [f32; 2],
    /// When true, ignores `prev_cells` and `prev_history` (first frame / resize).
    pub reset_history: bool,
    /// Elapsed time in seconds for animated materials (scaled by `reduce_motion` at caller).
    pub time_secs: f32,
    /// Optional palette colors in sRGB for nearest-color quantization.
    pub palette_colors: [Rgba8; 32],
    /// Number of valid entries in `palette_colors` (`0` = disabled).
    pub palette_len: u8,
}

impl Default for GlyphizeSettings {
    fn default() -> Self {
        Self {
            default_mode: GlyphMode::Ramp,
            global_edge_overlay: false,
            luma_curve: 1.0,
            edge_threshold: 0.08,
            edge_weight_luma: 1.0,
            edge_weight_material: 0.35,
            edge_weight_depth: 0.6,
            hysteresis: 0.15,
            motion_luma_threshold: 0.002,
            motion_depth_threshold: 0.001,
            sample_stride: 1,
            dither_strength: 0.0,
            world_origin_px: [0.0, 0.0],
            reset_history: false,
            time_secs: 0.0,
            palette_colors: [Rgba8::BLACK; 32],
            palette_len: 0,
        }
    }
}

/// Per-cell temporal history carried between frames for motion gating and
/// hysteresis (16 bytes, matching `GpuCellHistory` on the GPU).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CellHistory {
    /// Previous frame's average luma in this cell.
    pub prev_luma: f32,
    /// Previous frame's average depth in this cell.
    pub prev_depth: f32,
    /// Previous frame's dominant material ID.
    pub prev_material: u32,
    /// Previous frame's winning score.
    pub prev_score: f32,
}

/// Borrowed G-buffer and table inputs for [`reference_glyphize`].
#[derive(Debug)]
pub struct GlyphizeInputs<'a> {
    /// G-buffer width in pixels.
    pub width: u32,
    /// G-buffer height in pixels.
    pub height: u32,
    /// Cell dimensions in pixels `[cell_w, cell_h]`.
    pub cell_px: [u32; 2],
    /// Linear HDR lit colour (`width * height`, row-major).
    pub lit: &'a [[f32; 4]],
    /// Scene depth (`width * height`, row-major).
    pub depth: &'a [f32],
    /// Material IDs (`width * height`, row-major).
    pub material: &'a [u16],
    /// Linear HDR emissive (`width * height`, or empty for zero emissive).
    pub emissive: &'a [[f32; 4]],
    /// Resolved material table indexed by material ID.
    pub materials: &'a [ResolvedGlyphMaterial],
    /// Atlas glyph index used when a material ID is missing/out of range (`?`).
    pub placeholder_glyph: u32,
    /// Baked glyph shape descriptors indexed by atlas glyph index.
    pub descriptors: &'a [GlyphDesc],
    /// Previous frame's cell buffer (optional, for temporal stability).
    pub prev_cells: Option<&'a CellBuffer>,
    /// Previous frame's per-cell history (optional, for motion gating).
    pub prev_history: Option<&'a [CellHistory]>,
}

/// Runs the CPU reference glyphize algorithm and returns the resulting
/// [`CellBuffer`].
#[must_use]
pub fn reference_glyphize(inputs: &GlyphizeInputs<'_>, settings: &GlyphizeSettings) -> CellBuffer {
    reference_glyphize_with_history(inputs, settings).0
}

/// Runs the CPU reference glyphize algorithm and returns both the [`CellBuffer`]
/// and the updated [`CellHistory`] vector for multi-frame temporal testing.
#[must_use]
pub fn reference_glyphize_with_history(
    inputs: &GlyphizeInputs<'_>,
    settings: &GlyphizeSettings,
) -> (CellBuffer, Vec<CellHistory>) {
    let cell_w = inputs.cell_px[0].max(1);
    let cell_h = inputs.cell_px[1].max(1);
    let cols = inputs.width / cell_w;
    let rows = inputs.height / cell_h;

    let mut out = CellBuffer::new(cols, rows);
    let mut history_out = vec![CellHistory::default(); (cols as usize) * (rows as usize)];

    for cy in 0..rows {
        for cx in 0..cols {
            let idx = (cy as usize) * (cols as usize) + (cx as usize);
            let stats = compute_cell_stats(inputs, settings, cx, cy, cell_w, cell_h);

            let prev_cell = if settings.reset_history {
                None
            } else {
                inputs.prev_cells.and_then(|b| b.get(cx, cy))
            };
            let prev_hist = if settings.reset_history {
                None
            } else {
                inputs.prev_history.and_then(|h| h.get(idx).copied())
            };

            let (cell, hist) = evaluate_cell(
                inputs, settings, cx, cy, cell_w, cell_h, &stats, prev_cell, prev_hist,
            );
            out.set_cell(cx, cy, cell);
            history_out[idx] = hist;
        }
    }

    (out, history_out)
}

struct CellStats {
    avg_color: [f32; 3],
    avg_luma: f32,
    avg_depth: f32,
    emissive_avg: [f32; 3],
    dom_material: u16,
    edge_strength: f32,
    grad_x: f32,
    grad_y: f32,
    edge_dir_x: f32,
    edge_dir_y: f32,
    luma_grad: f32,
    grid_luma: [f32; COVERAGE_SAMPLES],
}

fn luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2]
}

#[allow(clippy::too_many_lines)]
fn compute_cell_stats(
    inputs: &GlyphizeInputs<'_>,
    settings: &GlyphizeSettings,
    cx: u32,
    cy: u32,
    cell_w: u32,
    cell_h: u32,
) -> CellStats {
    let stride = settings.sample_stride.max(1);
    let x0 = cx * cell_w;
    let y0 = cy * cell_h;

    let mut color_sum = [0.0_f32; 3];
    let mut emissive_sum = [0.0_f32; 3];
    let mut depth_sum = 0.0_f32;
    let mut depth_min = f32::INFINITY;
    let mut depth_max = f32::NEG_INFINITY;
    let mut count = 0_u32;

    let mut grid_sum = [0.0_f32; COVERAGE_SAMPLES];
    let mut grid_depth_sum = [0.0_f32; COVERAGE_SAMPLES];
    let mut grid_count = [0_u32; COVERAGE_SAMPLES];

    // Small stack-friendly material tally: (material_id, weighted_count).
    let mut mat_counts: Vec<(u16, u32)> = Vec::with_capacity(4);
    let mut raw_materials: Vec<u16> = Vec::with_capacity(64);

    let center_x_min = cell_w / 4;
    let center_x_max = (cell_w * 3) / 4;
    let center_y_min = cell_h / 4;
    let center_y_max = (cell_h * 3) / 4;
    let grid_w = u32::try_from(COVERAGE_WIDTH).unwrap_or(4);
    let grid_h = u32::try_from(COVERAGE_HEIGHT).unwrap_or(8);

    let mut ly = 0;
    while ly < cell_h {
        let py = y0 + ly;
        let gy = ((ly * grid_h) / cell_h).min(grid_h - 1);
        let mut lx = 0;
        while lx < cell_w {
            let px = x0 + lx;
            let p_idx = (py as usize) * (inputs.width as usize) + (px as usize);

            let lit = inputs.lit.get(p_idx).copied().unwrap_or([0.0; 4]);
            let d = inputs.depth.get(p_idx).copied().unwrap_or(0.0);
            let m = inputs.material.get(p_idx).copied().unwrap_or(0);
            let em = inputs.emissive.get(p_idx).copied().unwrap_or([0.0; 4]);

            let rgb = [lit[0].max(0.0), lit[1].max(0.0), lit[2].max(0.0)];
            let luma = luminance(rgb).clamp(0.0, 1.0);

            for c in 0..3 {
                color_sum[c] += rgb[c];
                emissive_sum[c] += em[c].max(0.0);
            }

            depth_sum += d;
            depth_min = depth_min.min(d);
            depth_max = depth_max.max(d);

            let gx = ((lx * grid_w) / cell_w).min(grid_w - 1);
            let g_idx = (gy as usize) * COVERAGE_WIDTH + (gx as usize);
            grid_sum[g_idx] += luma;
            grid_depth_sum[g_idx] += d;
            grid_count[g_idx] += 1;

            let is_center =
                lx >= center_x_min && lx < center_x_max && ly >= center_y_min && ly < center_y_max;
            let weight = if is_center { 2 } else { 1 };
            if let Some(entry) = mat_counts.iter_mut().find(|(id, _)| *id == m) {
                entry.1 += weight;
            } else {
                mat_counts.push((m, weight));
            }
            raw_materials.push(m);

            count += 1;
            lx += stride;
        }
        ly += stride;
    }

    let inv_count = if count > 0 { 1.0 / (count as f32) } else { 0.0 };
    let avg_color = color_sum.map(|s| s * inv_count);
    let avg_luma = luminance(avg_color).clamp(0.0, 1.0);
    let avg_depth = depth_sum * inv_count;
    let emissive_avg = emissive_sum.map(|s| s * inv_count);
    let dom_material = dominant_material(&mat_counts);
    let non_dom = raw_materials.iter().filter(|&&m| m != dom_material).count();
    let material_edge_fraction = (non_dom as f32) * inv_count;
    let depth_span = if count > 0 {
        (depth_max - depth_min).max(0.0)
    } else {
        0.0
    };

    let mut grid_luma = [avg_luma; COVERAGE_SAMPLES];
    let mut grid_depth = [avg_depth; COVERAGE_SAMPLES];
    for i in 0..COVERAGE_SAMPLES {
        if grid_count[i] > 0 {
            let inv = 1.0 / (grid_count[i] as f32);
            grid_luma[i] = grid_sum[i] * inv;
            grid_depth[i] = grid_depth_sum[i] * inv;
        }
    }

    // Compute gradients over the 4x8 downsampled grids (zero extra reads).
    let (grad_x, grad_y) = grid_gradient(&grid_luma);
    let (d_grad_x, d_grad_y) = grid_gradient(&grid_depth);
    let luma_grad = dmath::hypotf(grad_x, grad_y);

    let edge_dir_x = settings.edge_weight_luma * grad_x + settings.edge_weight_depth * d_grad_x;
    let edge_dir_y = settings.edge_weight_luma * grad_y + settings.edge_weight_depth * d_grad_y;

    let edge_strength = settings.edge_weight_luma * luma_grad
        + settings.edge_weight_material * material_edge_fraction
        + settings.edge_weight_depth * depth_span;

    CellStats {
        avg_color,
        avg_luma,
        avg_depth,
        emissive_avg,
        dom_material,
        edge_strength,
        grad_x,
        grad_y,
        edge_dir_x,
        edge_dir_y,
        luma_grad,
        grid_luma,
    }
}

fn dominant_material(mat_counts: &[(u16, u32)]) -> u16 {
    let mut dom = 0_u16;
    let mut best_weight = 0_u32;
    for &(m, w) in mat_counts {
        if w > best_weight || (w == best_weight && m < dom) {
            best_weight = w;
            dom = m;
        }
    }
    dom
}

fn grid_gradient(grid: &[f32; COVERAGE_SAMPLES]) -> (f32, f32) {
    let mut sum_dx = 0.0_f32;
    let mut sum_dy = 0.0_f32;
    for y in 0..COVERAGE_HEIGHT {
        let y_prev = y.saturating_sub(1);
        let y_next = (y + 1).min(COVERAGE_HEIGHT - 1);
        for x in 0..COVERAGE_WIDTH {
            let x_prev = x.saturating_sub(1);
            let x_next = (x + 1).min(COVERAGE_WIDTH - 1);
            let dx = grid[y * COVERAGE_WIDTH + x_next] - grid[y * COVERAGE_WIDTH + x_prev];
            let dy = grid[y_next * COVERAGE_WIDTH + x] - grid[y_prev * COVERAGE_WIDTH + x];
            sum_dx += if x > 0 && x + 1 < COVERAGE_WIDTH {
                dx * 0.5
            } else {
                dx
            };
            sum_dy += if y > 0 && y + 1 < COVERAGE_HEIGHT {
                dy * 0.5
            } else {
                dy
            };
        }
    }
    let inv = 1.0 / (COVERAGE_SAMPLES as f32);
    (sum_dx * inv, sum_dy * inv)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn evaluate_cell(
    inputs: &GlyphizeInputs<'_>,
    settings: &GlyphizeSettings,
    cx: u32,
    cy: u32,
    cell_w: u32,
    cell_h: u32,
    stats: &CellStats,
    prev_cell: Option<crate::cell::GpuCell>,
    prev_hist: Option<CellHistory>,
) -> (Cell, CellHistory) {
    let Some(mat) = inputs.materials.get(usize::from(stats.dom_material)) else {
        // Fail-soft placeholder: magenta `?` on black (architecture.md 11.7).
        let cell = Cell {
            glyph: inputs.placeholder_glyph,
            fg: Rgba8::new(255, 0, 255, 255),
            bg: Rgba8::BLACK,
            flags: CellFlags::default(),
        };
        let hist = CellHistory {
            prev_luma: stats.avg_luma,
            prev_depth: stats.avg_depth,
            prev_material: u32::from(stats.dom_material),
            prev_score: 0.0,
        };
        return (cell, hist);
    };

    let palette_count = usize::from(settings.palette_len).min(crate::palette::MAX_PALETTE_COLORS);
    let palette_linear: Vec<[f32; 3]> = settings.palette_colors[..palette_count]
        .iter()
        .map(|c| {
            [
                srgb_to_linear_f32(f32::from(c.r) / 255.0),
                srgb_to_linear_f32(f32::from(c.g) / 255.0),
                srgb_to_linear_f32(f32::from(c.b) / 255.0),
            ]
        })
        .collect();
    let (fg, bg, flags) = compute_cell_colors(mat, stats, &palette_linear);

    let animated =
        mat.animation.shimmer_amplitude > 1e-5 && mat.animation.shimmer_speed.abs() > 1e-5;
    // Motion gating: if the cell barely changed and material matches, keep prev glyph
    // (skipped for actively shimmering materials so water can animate on still frames).
    if !animated && let (Some(prev_c), Some(prev_h)) = (prev_cell, prev_hist) {
        let luma_delta = (stats.avg_luma - prev_h.prev_luma).abs();
        let depth_delta = (stats.avg_depth - prev_h.prev_depth).abs();
        if luma_delta < settings.motion_luma_threshold
            && depth_delta < settings.motion_depth_threshold
            && u32::from(stats.dom_material) == prev_h.prev_material
        {
            let cell = Cell {
                glyph: prev_c.glyph,
                fg,
                bg,
                flags,
            };
            let hist = CellHistory {
                prev_luma: stats.avg_luma,
                prev_depth: stats.avg_depth,
                prev_material: u32::from(stats.dom_material),
                prev_score: prev_h.prev_score,
            };
            return (cell, hist);
        }
    }

    let dither =
        bayer_4x4(cx, cy, cell_w, cell_h, settings.world_origin_px) * settings.dither_strength;
    #[allow(clippy::cast_precision_loss)]
    let shimmer = if animated {
        dmath::sinf(
            (cx as f32) * 0.73
                + (cy as f32) * 1.37
                + settings.time_secs * mat.animation.shimmer_speed,
        ) * mat.animation.shimmer_amplitude
    } else {
        0.0
    };
    let luma_adj =
        (dmath::powf(stats.avg_luma.clamp(0.0, 1.0), settings.luma_curve) + dither + shimmer)
            .clamp(0.0, 1.0);
    let effective_hysteresis = settings.hysteresis * mat.animation.stability.clamp(0.0, 1.0);

    let (mut chosen_glyph, mut chosen_score) = match mat.mode {
        GlyphMode::Ramp => select_ramp(
            mat,
            luma_adj,
            prev_cell.map(|c| c.glyph),
            effective_hysteresis,
        ),
        GlyphMode::EdgeRamp => {
            if stats.edge_strength > settings.edge_threshold && !mat.edge_glyphs.is_empty() {
                (
                    select_edge_glyph(mat, stats.edge_dir_x, stats.edge_dir_y),
                    0.0,
                )
            } else {
                select_ramp(
                    mat,
                    luma_adj,
                    prev_cell.map(|c| c.glyph),
                    effective_hysteresis,
                )
            }
        }
        GlyphMode::ShapeMatch => select_shape_match(
            mat,
            stats,
            inputs.descriptors,
            prev_cell.map(|c| c.glyph),
            effective_hysteresis,
        ),
    };

    // Independent edge overlay switch (spike S1d/S1e).
    if (mat.edge_overlay || settings.global_edge_overlay)
        && stats.edge_strength > settings.edge_threshold
        && !mat.edge_glyphs.is_empty()
    {
        chosen_glyph = select_edge_glyph(mat, stats.edge_dir_x, stats.edge_dir_y);
        chosen_score = 0.0;
    }

    let cell = Cell {
        glyph: chosen_glyph,
        fg,
        bg,
        flags,
    };
    let hist = CellHistory {
        prev_luma: stats.avg_luma,
        prev_depth: stats.avg_depth,
        prev_material: u32::from(stats.dom_material),
        prev_score: chosen_score,
    };
    (cell, hist)
}

fn select_ramp(
    mat: &ResolvedGlyphMaterial,
    luma_adj: f32,
    prev_glyph: Option<u32>,
    hysteresis: f32,
) -> (u32, f32) {
    if mat.ramp.is_empty() {
        return (0, 0.0);
    }
    let last = mat.ramp.len() - 1;
    if last == 0 {
        return (mat.ramp[0], 0.0);
    }

    let scaled = luma_adj * (last as f32);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let idx = (scaled + 0.5).floor().clamp(0.0, last as f32) as usize;
    let best_glyph = mat.ramp[idx];

    if let Some(prev) = prev_glyph
        && let Some(prev_idx) = mat.ramp.iter().position(|&g| g == prev)
    {
        let prev_center = (prev_idx as f32) / (last as f32);
        let margin = (0.5 + hysteresis) / (last as f32);
        if (luma_adj - prev_center).abs() <= margin {
            return (prev, (luma_adj - prev_center).abs());
        }
    }

    let best_center = (idx as f32) / (last as f32);
    (best_glyph, (luma_adj - best_center).abs())
}

fn select_edge_glyph(mat: &ResolvedGlyphMaterial, grad_x: f32, grad_y: f32) -> u32 {
    let n = mat.edge_glyphs.len();
    if n == 0 {
        return 0;
    }
    // Rotate gradient by 90 degrees to get the edge tangent in screen space (x right, y down).
    let tx = -grad_y;
    let ty = grad_x;
    let mut angle = dmath::atan2f(ty, tx);
    let pi = std::f32::consts::PI;
    if angle < 0.0 {
        angle += pi;
    }
    let shifted = (angle - std::f32::consts::FRAC_PI_2 + pi / 8.0).rem_euclid(pi);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let bucket = ((shifted / pi) * (n as f32)).floor() as usize % n;
    mat.edge_glyphs[bucket]
}

fn select_shape_match(
    mat: &ResolvedGlyphMaterial,
    stats: &CellStats,
    descriptors: &[GlyphDesc],
    prev_glyph: Option<u32>,
    hysteresis: f32,
) -> (u32, f32) {
    if mat.candidates.is_empty() {
        return select_ramp(mat, stats.avg_luma, prev_glyph, hysteresis);
    }

    let mut best_glyph = mat.candidates[0];
    let mut best_score = f32::INFINITY;
    let mut prev_score = f32::INFINITY;

    for &glyph_idx in &mat.candidates {
        let score = score_candidate(glyph_idx, mat, stats, descriptors);
        #[allow(clippy::float_cmp)]
        let is_better = score < best_score || (score == best_score && glyph_idx < best_glyph);
        if is_better {
            best_score = score;
            best_glyph = glyph_idx;
        }
        if prev_glyph == Some(glyph_idx) {
            prev_score = score;
        }
    }

    if let Some(prev) = prev_glyph
        && prev_score.is_finite()
        && prev_score - best_score <= hysteresis
    {
        return (prev, prev_score);
    }

    (best_glyph, best_score)
}

fn score_candidate_terms(
    glyph_idx: u32,
    mat: &ResolvedGlyphMaterial,
    stats: &CellStats,
    descriptors: &[GlyphDesc],
) -> Option<(f32, f32, f32, f32)> {
    let desc = descriptors.get(glyph_idx as usize)?;

    let mean_diff = stats.avg_luma - f32::from(desc.mean) / 255.0;
    let mean_term = mat.weights.mean * (mean_diff * mean_diff);

    let mut shape_sum = 0.0_f32;
    for i in 0..COVERAGE_SAMPLES {
        let diff = stats.grid_luma[i] - f32::from(desc.coverage[i]) / 255.0;
        shape_sum += diff * diff;
    }
    let shape_term = mat.weights.shape * (shape_sum / (COVERAGE_SAMPLES as f32));

    let ox = f32::from(desc.orientation[0]);
    let oy = f32::from(desc.orientation[1]);
    let olen = dmath::hypotf(ox, oy);
    let edge_err = if stats.luma_grad > 1e-4 && olen > 1e-4 {
        let norm_gx = stats.grad_x / stats.luma_grad;
        let norm_gy = stats.grad_y / stats.luma_grad;
        let norm_ox = ox / olen;
        let norm_oy = oy / olen;
        let dot = (norm_gx * norm_ox + norm_gy * norm_oy)
            .abs()
            .clamp(0.0, 1.0);
        1.0 - dot
    } else {
        0.0
    };
    let edge_term = mat.weights.edge * edge_err;
    let total = mean_term + shape_term + edge_term;
    Some((total, mean_term, shape_term, edge_term))
}

fn score_candidate(
    glyph_idx: u32,
    mat: &ResolvedGlyphMaterial,
    stats: &CellStats,
    descriptors: &[GlyphDesc],
) -> f32 {
    score_candidate_terms(glyph_idx, mat, stats, descriptors)
        .map_or(f32::INFINITY, |(total, _, _, _)| total)
}

/// Per-candidate error breakdown returned by [`inspect_cell`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CandidateScore {
    /// Atlas glyph index.
    pub glyph: u32,
    /// Weighted total error (lower is better).
    pub total_error: f32,
    /// Mean-coverage error term.
    pub mean_term: f32,
    /// 4x8 shape-grid error term.
    pub shape_term: f32,
    /// Edge-orientation error term.
    pub edge_term: f32,
}

/// Explanation of why a cell selected its winning glyph.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum WinnerReason {
    /// Dominant material ID was out of range; magenta `?` placeholder used.
    PlaceholderMissingMaterial {
        /// Missing material ID.
        material_id: u16,
    },
    /// Motion gating kept the previous frame's glyph.
    MotionGated {
        /// Absolute luma delta vs previous frame.
        luma_delta: f32,
        /// Absolute depth delta vs previous frame.
        depth_delta: f32,
    },
    /// Edge overlay or Mode B edge threshold triggered an edge glyph.
    EdgeOverlay {
        /// Edge strength that exceeded `edge_threshold`.
        edge_strength: f32,
    },
    /// Hysteresis kept the previous frame's glyph because the new candidate did not beat the margin.
    HysteresisKeptPrevious {
        /// Previous frame's glyph index.
        prev_glyph: u32,
        /// Winning score of the cell.
        score: f32,
        /// Effective hysteresis margin applied.
        effective_hysteresis: f32,
    },
    /// Standard selection by material mode.
    SelectedByMode {
        /// Material mode that ran.
        mode: GlyphMode,
        /// Winning score.
        score: f32,
    },
}

/// Detailed diagnostic breakdown for one cell `(cx, cy)` produced by [`inspect_cell`].
#[derive(Clone, Debug, PartialEq)]
pub struct CellInspection {
    /// Winning cell output (identical to [`reference_glyphize`]).
    pub cell: Cell,
    /// Updated temporal history for this cell.
    pub history: CellHistory,
    /// Average linear RGB scene colour.
    pub avg_color: [f32; 3],
    /// Average cell luma (`0..=1`).
    pub avg_luma: f32,
    /// Luma after curve, dithering, and shimmer adjustments.
    pub luma_adjusted: f32,
    /// Average scene depth.
    pub avg_depth: f32,
    /// Average linear HDR emissive colour.
    pub emissive_avg: [f32; 3],
    /// Dominant material ID in the cell block.
    pub dom_material: u16,
    /// Computed edge strength.
    pub edge_strength: f32,
    /// Combined luma+depth edge direction vector.
    pub edge_dir: [f32; 2],
    /// 4x8 downsampled cell block luma grid.
    pub grid_luma: [f32; COVERAGE_SAMPLES],
    /// Up to 8 best-scoring candidates (sorted best-first with lower-index tie-break).
    pub top_candidates: Vec<CandidateScore>,
    /// Reason the winning glyph was chosen.
    pub reason: WinnerReason,
}

/// Runs CPU diagnostic inspection on cell `(cx, cy)` using the exact same
/// statistics, tie-break, and temporal rules as [`reference_glyphize`].
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn inspect_cell(
    inputs: &GlyphizeInputs<'_>,
    settings: &GlyphizeSettings,
    cx: u32,
    cy: u32,
) -> Option<CellInspection> {
    let cell_w = inputs.cell_px[0].max(1);
    let cell_h = inputs.cell_px[1].max(1);
    let cols = inputs.width / cell_w;
    let rows = inputs.height / cell_h;
    if cx >= cols || cy >= rows {
        return None;
    }

    let idx = (cy as usize) * (cols as usize) + (cx as usize);
    let stats = compute_cell_stats(inputs, settings, cx, cy, cell_w, cell_h);

    let prev_cell = if settings.reset_history {
        None
    } else {
        inputs.prev_cells.and_then(|b| b.get(cx, cy))
    };
    let prev_hist = if settings.reset_history {
        None
    } else {
        inputs.prev_history.and_then(|h| h.get(idx).copied())
    };

    let (cell, history) = evaluate_cell(
        inputs, settings, cx, cy, cell_w, cell_h, &stats, prev_cell, prev_hist,
    );

    let Some(mat) = inputs.materials.get(usize::from(stats.dom_material)) else {
        return Some(CellInspection {
            cell,
            history,
            avg_color: stats.avg_color,
            avg_luma: stats.avg_luma,
            luma_adjusted: stats.avg_luma,
            avg_depth: stats.avg_depth,
            emissive_avg: stats.emissive_avg,
            dom_material: stats.dom_material,
            edge_strength: stats.edge_strength,
            edge_dir: [stats.edge_dir_x, stats.edge_dir_y],
            grid_luma: stats.grid_luma,
            top_candidates: Vec::new(),
            reason: WinnerReason::PlaceholderMissingMaterial {
                material_id: stats.dom_material,
            },
        });
    };

    let dither =
        bayer_4x4(cx, cy, cell_w, cell_h, settings.world_origin_px) * settings.dither_strength;
    let animated =
        mat.animation.shimmer_amplitude > 1e-5 && mat.animation.shimmer_speed.abs() > 1e-5;
    #[allow(clippy::cast_precision_loss)]
    let shimmer = if animated {
        dmath::sinf(
            (cx as f32) * 0.73
                + (cy as f32) * 1.37
                + settings.time_secs * mat.animation.shimmer_speed,
        ) * mat.animation.shimmer_amplitude
    } else {
        0.0
    };
    let luma_adjusted =
        (dmath::powf(stats.avg_luma.clamp(0.0, 1.0), settings.luma_curve) + dither + shimmer)
            .clamp(0.0, 1.0);
    let effective_hysteresis = settings.hysteresis * mat.animation.stability.clamp(0.0, 1.0);

    let mut top_candidates: Vec<CandidateScore> = mat
        .candidates
        .iter()
        .filter_map(|&g| {
            score_candidate_terms(g, mat, &stats, inputs.descriptors).map(
                |(total_error, mean_term, shape_term, edge_term)| CandidateScore {
                    glyph: g,
                    total_error,
                    mean_term,
                    shape_term,
                    edge_term,
                },
            )
        })
        .collect();
    top_candidates.sort_by(|a, b| {
        a.total_error
            .total_cmp(&b.total_error)
            .then_with(|| a.glyph.cmp(&b.glyph))
    });
    top_candidates.truncate(8);

    let reason = if !animated
        && let (Some(prev_c), Some(prev_h)) = (prev_cell, prev_hist)
        && (stats.avg_luma - prev_h.prev_luma).abs() < settings.motion_luma_threshold
        && (stats.avg_depth - prev_h.prev_depth).abs() < settings.motion_depth_threshold
        && u32::from(stats.dom_material) == prev_h.prev_material
        && cell.glyph == prev_c.glyph
    {
        WinnerReason::MotionGated {
            luma_delta: (stats.avg_luma - prev_h.prev_luma).abs(),
            depth_delta: (stats.avg_depth - prev_h.prev_depth).abs(),
        }
    } else if (mat.edge_overlay || settings.global_edge_overlay || mat.mode == GlyphMode::EdgeRamp)
        && stats.edge_strength > settings.edge_threshold
        && !mat.edge_glyphs.is_empty()
    {
        WinnerReason::EdgeOverlay {
            edge_strength: stats.edge_strength,
        }
    } else if let Some(prev_c) = prev_cell
        && cell.glyph == prev_c.glyph
        && effective_hysteresis > 0.0
    {
        WinnerReason::HysteresisKeptPrevious {
            prev_glyph: prev_c.glyph,
            score: history.prev_score,
            effective_hysteresis,
        }
    } else {
        WinnerReason::SelectedByMode {
            mode: mat.mode,
            score: history.prev_score,
        }
    };

    Some(CellInspection {
        cell,
        history,
        avg_color: stats.avg_color,
        avg_luma: stats.avg_luma,
        luma_adjusted,
        avg_depth: stats.avg_depth,
        emissive_avg: stats.emissive_avg,
        dom_material: stats.dom_material,
        edge_strength: stats.edge_strength,
        edge_dir: [stats.edge_dir_x, stats.edge_dir_y],
        grid_luma: stats.grid_luma,
        top_candidates,
        reason,
    })
}

fn srgb_to_linear_f32(v: f32) -> f32 {
    if v <= 0.04045 {
        v / 12.92
    } else {
        dmath::powf((v + 0.055) / 1.055, 2.4)
    }
}

fn quantize_rgba(rgba: Rgba8, palette_linear: &[[f32; 3]]) -> Rgba8 {
    if palette_linear.is_empty() || rgba.a == 0 {
        return rgba;
    }
    let lin = [
        srgb_to_linear_f32(f32::from(rgba.r) / 255.0),
        srgb_to_linear_f32(f32::from(rgba.g) / 255.0),
        srgb_to_linear_f32(f32::from(rgba.b) / 255.0),
    ];
    let q = crate::palette::quantize_linear(lin, palette_linear);
    Rgba8::new(
        linear_to_srgb(f64::from(q[0])),
        linear_to_srgb(f64::from(q[1])),
        linear_to_srgb(f64::from(q[2])),
        rgba.a,
    )
}

fn compute_cell_colors(
    mat: &ResolvedGlyphMaterial,
    stats: &CellStats,
    palette_linear: &[[f32; 3]],
) -> (Rgba8, Rgba8, CellFlags) {
    let base_rgb = [
        stats.avg_color[0].clamp(0.0, 1.0),
        stats.avg_color[1].clamp(0.0, 1.0),
        stats.avg_color[2].clamp(0.0, 1.0),
    ];

    let fg = match mat.color.fg {
        FgRule::FromScene { boost, saturate } => {
            let boosted = [
                base_rgb[0] * boost,
                base_rgb[1] * boost,
                base_rgb[2] * boost,
            ];
            let l = luminance(boosted);
            let sat = [
                (l + (boosted[0] - l) * saturate).clamp(0.0, 1.0),
                (l + (boosted[1] - l) * saturate).clamp(0.0, 1.0),
                (l + (boosted[2] - l) * saturate).clamp(0.0, 1.0),
            ];
            let q = crate::palette::quantize_linear(sat, palette_linear);
            Rgba8::new(
                linear_to_srgb(f64::from(q[0])),
                linear_to_srgb(f64::from(q[1])),
                linear_to_srgb(f64::from(q[2])),
                255,
            )
        }
        FgRule::Flat(rgba) => quantize_rgba(rgba, palette_linear),
    };

    let bg = match mat.color.bg {
        BgRule::Darken(factor) => {
            let f = factor.clamp(0.0, 1.0);
            let q = crate::palette::quantize_linear(
                [base_rgb[0] * f, base_rgb[1] * f, base_rgb[2] * f],
                palette_linear,
            );
            Rgba8::new(
                linear_to_srgb(f64::from(q[0])),
                linear_to_srgb(f64::from(q[1])),
                linear_to_srgb(f64::from(q[2])),
                255,
            )
        }
        BgRule::Flat(rgba) => quantize_rgba(rgba, palette_linear),
        BgRule::Transparent => Rgba8::TRANSPARENT,
    };

    let emissive_luma = luminance(stats.emissive_avg);
    let glow_val = if emissive_luma > 0.0 || mat.glow > 0.0 {
        (mat.glow + emissive_luma).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let flags = if glow_val > 0.0 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let param = (glow_val * 255.0).round().clamp(0.0, 255.0) as u8;
        CellFlags::GLOW.with_fx_param(param)
    } else {
        CellFlags::default()
    };

    (fg, bg, flags)
}

/// 4x4 Bayer ordered dithering in `[-0.5, 0.5)`, anchored to world coordinates.
fn bayer_4x4(cx: u32, cy: u32, cell_w: u32, cell_h: u32, world_origin_px: [f32; 2]) -> f32 {
    const BAYER: [f32; 16] = [
        0.0 / 16.0,
        8.0 / 16.0,
        2.0 / 16.0,
        10.0 / 16.0,
        12.0 / 16.0,
        4.0 / 16.0,
        14.0 / 16.0,
        6.0 / 16.0,
        3.0 / 16.0,
        11.0 / 16.0,
        1.0 / 16.0,
        9.0 / 16.0,
        15.0 / 16.0,
        7.0 / 16.0,
        13.0 / 16.0,
        5.0 / 16.0,
    ];
    #[allow(clippy::cast_possible_truncation)]
    let wx = ((world_origin_px[0] / (cell_w as f32)).floor() as i32) + cx.cast_signed();
    #[allow(clippy::cast_possible_truncation)]
    let wy = ((world_origin_px[1] / (cell_h as f32)).floor() as i32) + cy.cast_signed();
    let bx = wx.rem_euclid(4) as usize;
    let by = wy.rem_euclid(4) as usize;
    BAYER[by * 4 + bx] - 0.5
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material::{ColorRule, Weights};

    fn base_material(mode: GlyphMode) -> ResolvedGlyphMaterial {
        ResolvedGlyphMaterial {
            id: "test".to_owned(),
            mode,
            ramp: vec![0, 1, 2, 3, 4],
            edge_glyphs: vec![10, 11, 12, 13], // | / - \
            candidates: vec![20, 21],
            edge_overlay: false,
            color: ColorRule::default(),
            glow: 0.0,
            weights: Weights::default(),
            animation: crate::material::MaterialAnimation::default(),
        }
    }

    #[test]
    fn cell_history_is_sixteen_bytes() {
        assert_eq!(size_of::<CellHistory>(), 16);
    }

    #[test]
    fn mode_a_gradient_selects_monotonic_ramp() {
        let cols = 5_u32;
        let cell_px = [4_u32, 4];
        let w = cols * cell_px[0];
        let h = cell_px[1];
        let mut lit = vec![[0.0_f32; 4]; (w * h) as usize];
        for y in 0..h {
            for x in 0..w {
                let cx = x / cell_px[0];
                let v = (cx as f32) / ((cols - 1) as f32);
                lit[(y * w + x) as usize] = [v, v, v, 1.0];
            }
        }
        let depth = vec![0.5_f32; (w * h) as usize];
        let material = vec![0_u16; (w * h) as usize];
        let mats = [base_material(GlyphMode::Ramp)];

        let inputs = GlyphizeInputs {
            width: w,
            height: h,
            cell_px,
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &mats,
            placeholder_glyph: 99,
            descriptors: &[],
            prev_cells: None,
            prev_history: None,
        };
        let buf = reference_glyphize(&inputs, &GlyphizeSettings::default());
        let glyphs: Vec<u32> = (0..cols).map(|x| buf.get(x, 0).unwrap().glyph).collect();
        assert_eq!(glyphs, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn mode_b_and_edge_overlay_detect_depth_boundary() {
        let cell_px = [4_u32, 4];
        let w = 8_u32;
        let h = 4_u32;
        let lit = vec![[0.5_f32, 0.5, 0.5, 1.0]; (w * h) as usize];
        let mut depth = vec![0.1_f32; (w * h) as usize];
        // Cell 0 has a sharp left-to-right depth step -> vertical edge `|` (index 10).
        for y in 0..h {
            for x in 2..4 {
                depth[(y * w + x) as usize] = 0.9;
            }
        }
        let material = vec![0_u16; (w * h) as usize];
        let mut mat = base_material(GlyphMode::Ramp);
        mat.edge_overlay = true;
        let mats = [mat];

        let inputs = GlyphizeInputs {
            width: w,
            height: h,
            cell_px,
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &mats,
            placeholder_glyph: 99,
            descriptors: &[],
            prev_cells: None,
            prev_history: None,
        };
        let buf = reference_glyphize(&inputs, &GlyphizeSettings::default());
        assert_eq!(
            buf.get(0, 0).unwrap().glyph,
            10,
            "depth step picks edge glyph"
        );
        assert_eq!(buf.get(1, 0).unwrap().glyph, 2, "flat cell stays on ramp");
    }

    #[test]
    fn mode_c_picks_matching_shape_and_breaks_ties_by_lower_index() {
        let cell_px = [4_u32, 8];
        let w = 4_u32;
        let h = 8_u32;
        // Top half bright, bottom half dark.
        let mut lit = vec![[0.0_f32, 0.0, 0.0, 1.0]; (w * h) as usize];
        for y in 0..4 {
            for x in 0..w {
                lit[(y * w + x) as usize] = [1.0, 1.0, 1.0, 1.0];
            }
        }
        let depth = vec![0.5_f32; (w * h) as usize];
        let material = vec![0_u16; (w * h) as usize];

        let mut top_cov = [0_u8; COVERAGE_SAMPLES];
        top_cov[..16].fill(255);
        let mut bot_cov = [0_u8; COVERAGE_SAMPLES];
        bot_cov[16..].fill(255);

        let descriptors = vec![
            GlyphDesc::new(bot_cov, [0, 0]), // 0: bottom half
            GlyphDesc::new(top_cov, [0, 0]), // 1: top half (tie winner)
            GlyphDesc::new(top_cov, [0, 0]), // 2: identical top half (higher index)
        ];

        let mut mat = base_material(GlyphMode::ShapeMatch);
        // Put index 2 before index 1 to prove lower index wins ties regardless of order.
        mat.candidates = vec![0, 2, 1];
        let mats = [mat];

        let inputs = GlyphizeInputs {
            width: w,
            height: h,
            cell_px,
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &mats,
            placeholder_glyph: 99,
            descriptors: &descriptors,
            prev_cells: None,
            prev_history: None,
        };
        let buf = reference_glyphize(&inputs, &GlyphizeSettings::default());
        assert_eq!(buf.get(0, 0).unwrap().glyph, 1);
    }

    #[test]
    fn missing_material_renders_magenta_placeholder() {
        let cell_px = [4_u32, 4];
        let lit = vec![[0.2_f32; 4]; 16];
        let depth = vec![0.0_f32; 16];
        let material = vec![42_u16; 16];

        let inputs = GlyphizeInputs {
            width: 4,
            height: 4,
            cell_px,
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &[],
            placeholder_glyph: 77,
            descriptors: &[],
            prev_cells: None,
            prev_history: None,
        };
        let buf = reference_glyphize(&inputs, &GlyphizeSettings::default());
        let cell = buf.get(0, 0).unwrap();
        assert_eq!(cell.glyph, 77);
        assert_eq!(Rgba8::unpack(cell.fg), Rgba8::new(255, 0, 255, 255));
    }

    #[test]
    fn glow_and_color_rules_pack_into_cell() {
        let cell_px = [4_u32, 4];
        let lit = vec![[0.5_f32, 0.25, 0.0, 1.0]; 16];
        let emissive = vec![[0.6_f32, 0.6, 0.6, 1.0]; 16];
        let depth = vec![0.0_f32; 16];
        let material = vec![0_u16; 16];

        let mut mat = base_material(GlyphMode::Ramp);
        mat.glow = 0.2;
        mat.color = ColorRule {
            fg: FgRule::Flat(Rgba8::new(10, 20, 30, 255)),
            bg: BgRule::Transparent,
            palette: None,
        };
        let mats = [mat];

        let inputs = GlyphizeInputs {
            width: 4,
            height: 4,
            cell_px,
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &emissive,
            materials: &mats,
            placeholder_glyph: 99,
            descriptors: &[],
            prev_cells: None,
            prev_history: None,
        };
        let buf = reference_glyphize(&inputs, &GlyphizeSettings::default());
        let cell = buf.get(0, 0).unwrap();
        assert_eq!(Rgba8::unpack(cell.fg), Rgba8::new(10, 20, 30, 255));
        assert_eq!(Rgba8::unpack(cell.bg), Rgba8::TRANSPARENT);
        let flags = CellFlags::from_bits(cell.flags);
        assert!(flags.contains(CellFlags::GLOW));
        assert!(flags.fx_param() > 0);
    }

    #[test]
    fn hysteresis_and_motion_gating_stabilize_small_perturbations() {
        let cell_px = [4_u32, 4];
        let lit1 = vec![[0.24_f32, 0.24, 0.24, 1.0]; 16];
        let lit2 = vec![[0.26_f32, 0.26, 0.26, 1.0]; 16];
        let depth = vec![0.5_f32; 16];
        let material = vec![0_u16; 16];
        let mats = [base_material(GlyphMode::Ramp)];

        let settings = GlyphizeSettings::default();
        let inputs1 = GlyphizeInputs {
            width: 4,
            height: 4,
            cell_px,
            lit: &lit1,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &mats,
            placeholder_glyph: 99,
            descriptors: &[],
            prev_cells: None,
            prev_history: None,
        };
        let (buf1, hist1) = reference_glyphize_with_history(&inputs1, &settings);

        let inputs2 = GlyphizeInputs {
            lit: &lit2,
            prev_cells: Some(&buf1),
            prev_history: Some(&hist1),
            ..inputs1
        };
        let (buf2, _) = reference_glyphize_with_history(&inputs2, &settings);
        assert_eq!(buf2.get(0, 0).unwrap().glyph, buf1.get(0, 0).unwrap().glyph);
    }

    #[test]
    fn inspect_cell_matches_reference_glyphize() {
        let mut mat = base_material(GlyphMode::ShapeMatch);
        mat.candidates = vec![0, 1, 2, 3];
        let mut d0 = GlyphDesc::default();
        d0.mean = 10;
        let mut d1 = GlyphDesc::default();
        d1.mean = 80;
        let mut d2 = GlyphDesc::default();
        d2.mean = 160;
        let mut d3 = GlyphDesc::default();
        d3.mean = 240;
        let descriptors = [d0, d1, d2, d3];

        let width = 12_u32;
        let height = 12_u32;
        let total = (width * height) as usize;
        let lit = vec![[0.6, 0.6, 0.6, 1.0]; total];
        let depth = vec![1.0; total];
        let mut material = vec![0_u16; total];
        // Make bottom-right cell an out-of-range material ID to test placeholder reason.
        for py in 6..12 {
            for px in 6..12 {
                material[(py * width + px) as usize] = 99;
            }
        }
        let mats = [mat];
        let inputs = GlyphizeInputs {
            width,
            height,
            cell_px: [6, 6],
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &mats,
            placeholder_glyph: 42,
            descriptors: &descriptors,
            prev_cells: None,
            prev_history: None,
        };
        let settings = GlyphizeSettings::default();
        let buf = reference_glyphize(&inputs, &settings);

        for cy in 0..2 {
            for cx in 0..2 {
                let inspected = inspect_cell(&inputs, &settings, cx, cy).expect("inspect cell");
                let expected = buf.get(cx, cy).expect("cell");
                assert_eq!(inspected.cell.glyph, expected.glyph);
                assert_eq!(inspected.cell.fg.pack(), expected.fg);
                assert_eq!(inspected.cell.bg.pack(), expected.bg);
                if cx == 1 && cy == 1 {
                    assert!(matches!(
                        inspected.reason,
                        WinnerReason::PlaceholderMissingMaterial { material_id: 99 }
                    ));
                } else {
                    assert_eq!(inspected.top_candidates.len(), 4);
                }
            }
        }
        assert!(inspect_cell(&inputs, &settings, 2, 0).is_none());
    }
}
