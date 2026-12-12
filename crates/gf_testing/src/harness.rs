//! The headless harness.
//!
//! A run of a game without a window: the same app, the same stages and
//! the same clock, but with no screen and no render (docs/architecture.md
//! 5.3). The harness collects the hash of every tick, which is what a
//! determinism test compares (docs/architecture.md 15.4).

use gf_app::{App, AppError};
use gf_sim::Tick;
use gf_sim::hash::StateHash;
use gf_sim::input::{ActionFrame, SimInput};
use gf_sim::replay::Replay;

/// A run of a game without a window.
pub struct Headless {
    /// The app that is running.
    app: App,
    /// The hash of the state after every tick.
    hashes: Vec<(Tick, StateHash)>,
    /// The input of every tick, for the replay.
    inputs: Vec<SimInput>,
}

impl Headless {
    /// A run of a game.
    #[must_use]
    pub fn new(app: App) -> Self {
        Self {
            app,
            hashes: Vec::new(),
            inputs: Vec::new(),
        }
    }

    /// The app that is running.
    #[must_use]
    pub fn app(&self) -> &App {
        &self.app
    }

    /// The app that is running, to change it.
    pub fn app_mut(&mut self) -> &mut App {
        &mut self.app
    }

    /// Runs one tick and takes the hash of the state.
    pub fn step(&mut self) -> StateHash {
        self.step_with(ActionFrame::new())
    }

    /// Runs one tick with a frame of actions, and takes the hash of the
    /// state.
    pub fn step_with(&mut self, actions: ActionFrame) -> StateHash {
        let tick = self.app.clock().tick();
        let input = SimInput {
            tick,
            actions,
            commands: Vec::new(),
        };
        self.inputs.push(input.clone());
        self.app.sim_tick_with(input);
        let hash = gf_world::state_hash(self.app.world_mut());
        self.hashes.push((tick, hash));
        hash
    }

    /// Runs a number of ticks.
    ///
    /// # Errors
    ///
    /// Returns an error when a plugin is missing something.
    pub fn run(&mut self, ticks: u64) -> Result<(), AppError> {
        for _ in 0..ticks {
            self.step();
        }
        Ok(())
    }

    /// The hashes of the run, one for every tick.
    #[must_use]
    pub fn hashes(&self) -> &[(Tick, StateHash)] {
        &self.hashes
    }

    /// The replay of the run.
    ///
    /// The seed is the one of the game; the harness does not know it,
    /// so the caller says it.
    #[must_use]
    pub fn replay(&self, seed: u64) -> Replay {
        let mut replay = Replay::new(seed);
        replay.inputs.clone_from(&self.inputs);
        replay.checkpoints.clone_from(&self.hashes);
        replay
    }

    /// Plays a replay: the app is stepped with the input of the replay.
    ///
    /// The hashes of the run are collected as they are, so that they can
    /// be compared with the ones of the replay (docs/architecture.md
    /// 15.4).
    ///
    /// # Errors
    ///
    /// Returns an error when the replay has no input for a tick of the
    /// run.
    pub fn play(replay: &Replay, app: App) -> Result<Self, ReplayError> {
        let mut run = Self::new(app);
        for input in &replay.inputs {
            let Some(expected) = replay
                .checkpoints
                .iter()
                .find(|(tick, _)| *tick == input.tick)
            else {
                return Err(ReplayError::NoCheckpoint {
                    tick: input.tick.as_u64(),
                });
            };
            run.inputs.push(input.clone());
            run.app.sim_tick_with(input.clone());
            let hash = gf_world::state_hash(run.app.world_mut());
            if hash != expected.1 {
                return Err(ReplayError::Hash {
                    tick: input.tick.as_u64(),
                    expected: expected.1,
                    found: hash,
                });
            }
            run.hashes.push((input.tick, hash));
        }
        Ok(run)
    }
}

/// What can go wrong when a replay is played.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ReplayError {
    /// The replay has no hash for a tick of the run.
    #[error("the replay has no hash for tick {tick}")]
    NoCheckpoint {
        /// The tick that is missing.
        tick: u64,
    },

    /// The state of the run is not the state of the replay.
    #[error("tick {tick} has the hash {found}, the replay says {expected}")]
    Hash {
        /// The tick that is different.
        tick: u64,
        /// The hash of the replay.
        expected: StateHash,
        /// The hash of the run.
        found: StateHash,
    },
}
