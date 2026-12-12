// Cell-space compute effects (wave distortion, dissolve).
// Prepended at runtime with `gf_cellgrid::cell::gpu_cell_wgsl()`.

struct CellFxUniforms {
    grid: vec2<u32>,
    time: f32,
    wave_amp_cells: f32,
    wave_freq: f32,
    wave_speed: f32,
    dissolve: f32,
    seed: u32,
};

@group(0) @binding(0) var<uniform> F: CellFxUniforms;
@group(0) @binding(1) var<storage, read> cells_in: array<Cell>;
@group(0) @binding(2) var<storage, read_write> cells_out: array<Cell>;

const FLAG_PROTECTED: u32 = 16u;

fn hash_cell(x: u32, y: u32, seed: u32) -> f32 {
    var h = (x * 73856093u) ^ (y * 19349663u) ^ (seed * 83492791u);
    h = (h ^ (h >> 16u)) * 0x45d9f3bu;
    h = (h ^ (h >> 16u)) * 0x45d9f3bu;
    h = h ^ (h >> 16u);
    return f32(h & 0x00ffffffu) / 16777216.0;
}

@compute @workgroup_size(8, 8, 1)
fn cs_cell_fx(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= F.grid.x || id.y >= F.grid.y) {
        return;
    }

    let idx = id.y * F.grid.x + id.x;
    let orig = cells_in[idx];

    if ((orig.flags & FLAG_PROTECTED) != 0u) {
        cells_out[idx] = orig;
        return;
    }

    var cell = orig;
    if (abs(F.wave_amp_cells) > 0.0001) {
        let phase = f32(id.y) * F.wave_freq + F.time * F.wave_speed;
        let dx = i32(round(sin(phase) * F.wave_amp_cells));
        let sx = u32(clamp(i32(id.x) + dx, 0, i32(F.grid.x) - 1));
        let sampled = cells_in[id.y * F.grid.x + sx];
        if ((sampled.flags & FLAG_PROTECTED) == 0u) {
            cell = sampled;
        }
    }

    if (F.dissolve > 0.0001) {
        let threshold = hash_cell(id.x, id.y, F.seed);
        if (threshold < F.dissolve) {
            cell.glyph = 0u;
            cell.flags = 0u;
        }
    }

    cells_out[idx] = cell;
}
