//! Spike S6: 10,000-tick cross-platform determinism proof.
//!
//! Exercises fixed-point [`Vec2Fx`], pure-Rust [`gf_core::dmath`]
//! transcendentals (`sinf`, `cosf`, `atan2f`), IEEE `f32::sqrt`, [`SimRng`]
//! named streams, and [`gf_world::state_hash`] over 10,000 ticks.
//!
//! Pinned hashes at ticks 999, 4999, and 9999 must match identically
//! across macOS arm64, Ubuntu x64, and Windows x64 in CI.

use gf_app::{App, Plugin, SimStage};
use gf_core::dmath;
use gf_core::random::SimRng;
use gf_testing::Headless;
use gf_world::Vec2Fx;
use gf_world::components::{TickInput, Transform25};
use gf_world::ecs::{Component, Query, Res};

const SEED: u64 = 0x56_0000_2026_1212;
const TICKS: u64 = 10_000;

#[derive(Component)]
struct OrbitActor {
    rng: SimRng,
    phase: i32,
}

#[allow(
    clippy::needless_pass_by_value,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]
fn orbit_step(mut actors: Query<(&mut OrbitActor, &mut Transform25)>, input: Res<TickInput>) {
    let tick_f = (input.0.tick.as_u64() % 3600) as f32 * 0.017_453_292;
    for (mut actor, mut transform) in &mut actors {
        let jitter = i32::try_from(actor.rng.next_u32() % 17).unwrap_or(0) - 8;
        actor.phase = actor.phase.wrapping_add(16 + jitter);

        let angle = tick_f + (actor.phase as f32) * 0.001;
        let radius = 12.0 + ((actor.phase.abs() % 256) as f32).sqrt();
        let dx = (dmath::cosf(angle) * radius) as i32;
        let dy = (dmath::sinf(angle) * radius) as i32;
        let heading = dmath::atan2f(dy as f32, dx as f32);
        let dz = (heading * 10.0) as i32;

        transform.position = transform.position + Vec2Fx::new(dx, dy);
        transform.height = transform.height.wrapping_add(dz);
    }
}

struct SpikeS6Plugin;

impl Plugin for SpikeS6Plugin {
    fn name(&self) -> &'static str {
        "spike_s6"
    }

    fn build(&self, app: &mut App) {
        app.add_sim_system(SimStage::Update, orbit_step);
    }
}

fn build_app() -> App {
    let mut app = App::new();
    app.add_plugin(SpikeS6Plugin);

    let root = SimRng::from_seed(SEED);
    for (i, name) in ["alpha", "beta", "gamma"].iter().enumerate() {
        let idx = i32::try_from(i).unwrap_or(0);
        let entity = app.spawn(OrbitActor {
            rng: root.stream(name),
            phase: idx * 100,
        });
        app.world_mut()
            .entity_mut(entity)
            .insert(Transform25::at(Vec2Fx::new(idx * 256, 0)));
    }

    app
}

#[test]
fn ten_thousand_ticks_are_deterministic_and_pinned() {
    let mut first = Headless::new(build_app());
    first.run(TICKS).expect("first 10k run succeeds");

    let mut second = Headless::new(build_app());
    second.run(TICKS).expect("second 10k run succeeds");

    assert_eq!(first.hashes().len(), 10_000);
    assert_eq!(
        first.hashes(),
        second.hashes(),
        "two 10,000-tick runs must be bit-identical"
    );

    let h1000 = first.hashes()[999].1;
    let h5000 = first.hashes()[4999].1;
    let h10000 = first.hashes()[9999].1;

    assert_eq!(format!("{h1000:?}"), "StateHash(6811814793964795928)");
    assert_eq!(format!("{h5000:?}"), "StateHash(15604152201611803911)");
    assert_eq!(format!("{h10000:?}"), "StateHash(4033462018286523523)");
}
