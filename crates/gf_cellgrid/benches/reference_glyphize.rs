//! Benchmarks of the CPU reference glyphize (docs/architecture.md 15.1).
//!
//! The GPU pass is measured by `FrameTimer` in a live window; this bench
//! is the CPU oracle's cost — what CI can track without one.

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use gf_cellgrid::desc::GlyphDesc;
use gf_cellgrid::glyphize::{GlyphizeInputs, GlyphizeSettings, reference_glyphize};
use gf_cellgrid::material::GlyphMode;
use gf_cellgrid::material::{ColorRule, MaterialAnimation, ResolvedGlyphMaterial, Weights};

fn base_material(mode: GlyphMode, id: &str) -> ResolvedGlyphMaterial {
    ResolvedGlyphMaterial {
        id: id.to_owned(),
        mode,
        ramp: vec![0, 1, 2, 3, 4],
        edge_glyphs: vec![10, 11, 12, 13],
        candidates: vec![20, 21, 22, 23],
        edge_overlay: false,
        color: ColorRule::default(),
        glow: 0.0,
        weights: Weights::default(),
        animation: MaterialAnimation::default(),
    }
}

/// The benches of one material mode over a synthetic 1080p G-buffer: a
/// lit gradient in three bands of materials — about 28.8k cells at
/// 6x12, the size the performance targets name (§9.8).
fn bench_reference_glyphize(c: &mut Criterion) {
    let (w, h) = (1920_u32, 1080_u32);
    let cell_px = [6_u32, 12];
    let pixels = usize::try_from(w * h).expect("size fits");

    let mut lit = vec![[0.0_f32; 4]; pixels];
    let mut material = vec![0_u16; pixels];
    for y in 0..usize::try_from(h).expect("size fits") {
        for x in 0..usize::try_from(w).expect("size fits") {
            let at = y * usize::try_from(w).expect("size fits") + x;
            let v = f32::from(u8::try_from((x + y) % 256).unwrap_or(0)) / 255.0;
            lit[at] = [v, v * 0.8, v * 0.6, 1.0];
            material[at] = u16::try_from((y / 120) % 3).unwrap_or(0);
        }
    }
    let depth = vec![0.5_f32; pixels];
    let descriptors = vec![GlyphDesc::default(); 32];

    let mut group = c.benchmark_group("reference_glyphize");
    group.throughput(Throughput::Elements(u64::from(w * h)));
    for mode in [GlyphMode::Ramp, GlyphMode::EdgeRamp, GlyphMode::ShapeMatch] {
        let materials = vec![
            base_material(mode, "bench0"),
            base_material(mode, "bench1"),
            base_material(mode, "bench2"),
        ];
        let inputs = GlyphizeInputs {
            width: w,
            height: h,
            cell_px,
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &materials,
            placeholder_glyph: 0,
            descriptors: &descriptors,
            prev_cells: None,
            prev_history: None,
        };
        group.bench_with_input(
            BenchmarkId::new("1080p", format!("{mode:?}")),
            &inputs,
            |b, inputs| {
                b.iter(|| {
                    black_box(reference_glyphize(
                        black_box(inputs),
                        &GlyphizeSettings::default(),
                    ))
                });
            },
        );
    }
    group.finish();
}

criterion_group!(benches, bench_reference_glyphize);
criterion_main!(benches);
