//! Benchmarks of the vertical slice's simulation tick (docs/architecture.md
//! 15.1): what a headless server or a CI determinism run pays per tick.

use std::hint::black_box;

use criterion::{BenchmarkId, Criterion, criterion_group, criterion_main};
use gf_sim::input::ActionFrame;
use vertical_slice::sim::{SliceSim, actions};

fn ticks_of(n: u64, held: &[u16], pressed: &[u16]) -> impl Iterator<Item = ActionFrame> {
    (0..n).map(move |_| ActionFrame {
        held: held.to_vec(),
        pressed: pressed.to_vec(),
        ..ActionFrame::default()
    })
}

fn bench_slice_sim(c: &mut Criterion) {
    let mut group = c.benchmark_group("slice_sim");

    for (name, held, pressed) in [
        ("idle", vec![], vec![]),
        ("walking", vec![actions::RIGHT, actions::UP], vec![]),
    ] {
        group.bench_with_input(
            BenchmarkId::new("600_ticks", name),
            &(held, pressed),
            |b, (held, pressed)| {
                b.iter(|| {
                    let mut sim = SliceSim::new(777, None);
                    let mut audio = gf_audio::AudioEventQueue::new();
                    for frame in ticks_of(600, held, pressed) {
                        sim.step(black_box(&frame), &mut audio);
                    }
                    black_box(sim.state_hash())
                });
            },
        );
    }
    group.finish();
}

criterion_group!(benches, bench_slice_sim);
criterion_main!(benches);
