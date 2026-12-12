//! The determinism test, and the first replay.
//!
//! The recipe is the one of docs/architecture.md 15.4: a replay is
//! played twice, the two runs are the same, and they are the ones the
//! replay says.
//!
//! The replay of the file is made by the test below with
//! `GLYPHFORGE_WRITE_REPLAY=1 cargo test -p gf_testing`, and the diff of
//! the file is the diff of the game.

use std::path::Path;

use gf_app::{App, Plugin, SimStage};
use gf_core::random::SimRng;
use gf_sim::Tick;
use gf_sim::hash::StateHash;
use gf_sim::input::ActionFrame;
use gf_sim::replay::Replay;
use gf_testing::Headless;
use gf_world::Vec2Fx;
use gf_world::components::{TickInput, Transform25};
use gf_world::ecs::{Component, Query, Res};

/// The seed of the run.
const SEED: u64 = 0x5eed_1234_abcd_0001;

/// The number of ticks of the run.
const TICKS: u64 = 120;

/// The file of the replay.
const REPLAY: &str = "tests/data/slice_basic.replay";

/// The action of the thing that walks to the right.
const RIGHT: u16 = 1;

/// The action of the thing that walks to the left.
const LEFT: u16 = 2;

/// How far the thing walks in a tick, in sub-units.
const STEP: i32 = 64;

/// A thing that walks about the world.
#[derive(Component)]
struct Wanderer {
    /// The stream of the randomness of this thing.
    ///
    /// The stream is named, so that the thing does not change the
    /// outcomes of anything else (docs/architecture.md 6.4).
    rng: SimRng,
}

/// The thing walks, and now and then it turns about.
// The parameters of a system are taken by value: that is what the ECS
// asks for.
#[allow(clippy::needless_pass_by_value)]
fn wander(mut wanderers: Query<(&mut Wanderer, &mut Transform25)>, input: Res<TickInput>) {
    for (mut wanderer, mut transform) in &mut wanderers {
        let actions = &input.0.actions;
        let mut step = 0;
        if actions.is_pressed(RIGHT) {
            step += 1;
        }
        if actions.is_pressed(LEFT) {
            step -= 1;
        }
        let step = step * STEP;

        // Every so often the thing turns about, and that is the only
        // randomness in the game.
        let turn = wanderer.rng.next_u32() % 8 == 0;
        let step = if turn { -step } else { step };

        transform.position = transform.position + Vec2Fx::new(step, 0);
    }
}

/// The plugin of the little game.
struct WanderPlugin;

impl Plugin for WanderPlugin {
    fn name(&self) -> &'static str {
        "wander"
    }

    fn build(&self, app: &mut App) {
        app.add_sim_system(SimStage::Update, wander);
    }
}

/// The game: a world with one thing in it.
fn game() -> App {
    let mut app = App::new();
    app.add_plugin(WanderPlugin);

    let entity = app.spawn(Wanderer {
        rng: SimRng::from_seed(SEED).stream("wander"),
    });
    app.world_mut()
        .entity_mut(entity)
        .insert(Transform25::at(Vec2Fx::new(0, 0)));

    app
}

/// The actions of a tick of the run: the thing walks to the right, and
/// now and then to the left.
fn actions_of(tick: Tick) -> ActionFrame {
    let mut frame = ActionFrame::new();
    if tick.as_u64().is_multiple_of(7) {
        frame.pressed.push(LEFT);
    } else {
        frame.pressed.push(RIGHT);
    }
    frame
}

/// The run of the game, with the actions of every tick.
fn run() -> Headless {
    let mut run = Headless::new(game());
    for _ in 0..TICKS {
        let tick = run.app().clock().tick();
        run.step_with(actions_of(tick));
    }
    run
}

#[test]
fn a_replay_is_the_same_run_twice() {
    let replay = Replay::read(Path::new(REPLAY)).expect("the replay is there");

    let first = Headless::play(&replay, game()).expect("the replay plays");
    let second = Headless::play(&replay, game()).expect("the replay plays");

    assert_eq!(first.hashes(), second.hashes(), "the two runs are the same");
    assert_eq!(
        first.hashes(),
        replay.checkpoints.as_slice(),
        "the run is the one the replay says"
    );
}

#[test]
fn the_run_is_the_same_every_time() {
    let first = run();
    let second = run();

    assert_eq!(first.hashes(), second.hashes());
    assert!(
        !first.hashes().is_empty(),
        "the run has the hashes of every tick"
    );
}

#[test]
fn the_hash_of_a_tick_is_the_state_of_the_world() {
    let run = run();
    let (tick, hash) = run.hashes()[0];
    assert_eq!(tick.as_u64(), 0);
    assert_ne!(hash, StateHash::new(), "the world has something in it");
}

#[test]
fn the_replay_of_the_file_is_the_run() {
    let run = run();
    let replay = run.replay(SEED);

    // The file is written when the test is told to, so that a change in
    // the game can be made on purpose.
    if std::env::var("GLYPHFORGE_WRITE_REPLAY").is_ok() {
        let path = Path::new(REPLAY);
        if let Some(directory) = path.parent() {
            std::fs::create_dir_all(directory).expect("the directory is made");
        }
        replay.write(path).expect("the replay is written");
    }

    let read = Replay::read(Path::new(REPLAY)).expect("the replay is there");
    assert_eq!(read, replay, "the file is the run");
}
