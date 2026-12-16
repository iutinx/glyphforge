//! Deterministic simulation for fisch.
//!
//! The plan is `docs/new-plan.md`. F1 owns the modes, the camera the fisher
//! stands at, and the transitions between the screens; the cast, the wait,
//! the bite and the reel are F2, and the inventory and the economy are F4.
//! The simulation is deterministic: no wall clock, no iteration order, and
//! the only randomness is a `SimRng` stream named by the state
//! (docs/architecture.md 6.2).

use gf_core::fixed::Vec2Fx;
use gf_core::time::Tick;
use gf_sim::hash::StateHash;
use gf_sim::input::ActionFrame;
use serde::{Deserialize, Serialize};

/// Action IDs matching the order in `assets/bindings.ron`.
pub mod actions {
    /// Move up.
    pub const UP: u16 = 0;
    /// Move down.
    pub const DOWN: u16 = 1;
    /// Move left.
    pub const LEFT: u16 = 2;
    /// Move right.
    pub const RIGHT: u16 = 3;
    /// Interact / confirm.
    pub const CONFIRM: u16 = 4;
    /// Cancel / back.
    pub const CANCEL: u16 = 5;
    /// Cast the rod.
    pub const CAST: u16 = 6;
    /// Reel in.
    pub const REEL: u16 = 7;
    /// Pause.
    pub const PAUSE: u16 = 8;
    /// UI up.
    pub const UI_UP: u16 = 9;
    /// UI down.
    pub const UI_DOWN: u16 = 10;
    /// UI left.
    pub const UI_LEFT: u16 = 11;
    /// UI right.
    pub const UI_RIGHT: u16 = 12;
    /// UI confirm.
    pub const UI_CONFIRM: u16 = 13;
    /// UI cancel.
    pub const UI_CANCEL: u16 = 14;
}

/// The screen the game is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FischMode {
    /// The title screen.
    #[default]
    Title,
    /// Standing on the dock, the pond ahead.
    Dock,
    /// The rod is out and the bobber is on the water.
    Cast,
    /// Waiting for a bite.
    Wait,
    /// The tension mini-game.
    Reel,
    /// What the line brought up.
    CatchResult,
    /// Buying and selling.
    Shop,
    /// What the fisher carries.
    Inventory,
    /// The pause menu.
    Pause,
}

/// Complete deterministic state of the fisch simulation.
#[derive(Clone)]
pub struct FischSim {
    /// The tick of the simulation.
    pub tick: Tick,
    /// The seed of the run.
    pub seed: u64,
    /// The screen the game is on.
    pub mode: FischMode,
    /// The screen to go back to when the pause menu closes.
    pub pre_pause_mode: FischMode,
    /// Where the fisher stands on the dock, in sub-units.
    pub player_pos: Vec2Fx,
    /// How many coins the fisher has.
    pub coins: u32,
    /// The rod tier, which gates the biomes (F5).
    pub rod_tier: u8,
    /// The last thing the line brought up, for the result screen.
    pub last_catch: Option<String>,
}

impl FischSim {
    /// A new simulation on the title screen, at the dock of the pond.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            tick: Tick::ZERO,
            seed,
            mode: FischMode::Title,
            pre_pause_mode: FischMode::Dock,
            player_pos: Vec2Fx::new(640, 384),
            coins: 0,
            rod_tier: 0,
            last_catch: None,
        }
    }

    /// Advances the simulation by one tick.
    pub fn step(&mut self, input: &ActionFrame) {
        self.tick = self.tick.next();

        match self.mode {
            FischMode::Title | FischMode::CatchResult => {
                if input.is_pressed(actions::CONFIRM) || input.is_pressed(actions::UI_CONFIRM) {
                    self.mode = FischMode::Dock;
                }
            }
            FischMode::Dock => {
                if input.is_pressed(actions::CAST) {
                    // F2 gives this a cast, a wait and a bite; F1 only
                    // turns the screen over.
                    self.mode = FischMode::Cast;
                } else if input.is_pressed(actions::PAUSE) {
                    self.pre_pause_mode = FischMode::Dock;
                    self.mode = FischMode::Pause;
                }
            }
            FischMode::Cast => {
                if input.is_pressed(actions::CANCEL) || input.is_pressed(actions::PAUSE) {
                    self.mode = FischMode::Dock;
                }
            }
            FischMode::Wait | FischMode::Reel => {
                // F2: the bite, the tension, the catch.
                if input.is_pressed(actions::CANCEL) {
                    self.mode = FischMode::Dock;
                }
            }
            FischMode::Shop | FischMode::Inventory => {
                if input.is_pressed(actions::CANCEL) {
                    self.mode = FischMode::Dock;
                }
            }
            FischMode::Pause => {
                if input.is_pressed(actions::CANCEL)
                    || input.is_pressed(actions::PAUSE)
                    || input.is_pressed(actions::UI_CANCEL)
                {
                    self.mode = self.pre_pause_mode;
                }
            }
        }
    }

    /// A hash of the simulation state, for the determinism tests and the
    /// replays.
    #[must_use]
    pub fn state_hash(&self) -> StateHash {
        let mut hash = StateHash::new();
        hash.write_tick(self.tick);
        hash.write_u64(self.seed);
        hash.write(&[self.mode as u8]);
        hash.write_i32(self.player_pos.x);
        hash.write_i32(self.player_pos.y);
        hash.write(&self.coins.to_le_bytes());
        hash.write(&[self.rod_tier]);
        match &self.last_catch {
            Some(catch) => {
                hash.write(&[1]);
                hash.write_str(catch);
            }
            None => hash.write(&[0]),
        }
        hash.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame with one action pressed.
    fn frame(action: u16) -> ActionFrame {
        let mut frame = ActionFrame::new();
        frame.pressed.push(action);
        frame
    }

    #[test]
    fn the_title_opens_the_dock() {
        let mut sim = FischSim::new(1);
        assert_eq!(sim.mode, FischMode::Title);

        sim.step(&frame(actions::UI_CONFIRM));
        assert_eq!(sim.mode, FischMode::Dock);
    }

    #[test]
    fn the_dock_casts_and_the_pause_comes_back() {
        let mut sim = FischSim::new(1);
        sim.mode = FischMode::Dock;

        sim.step(&frame(actions::CAST));
        assert_eq!(sim.mode, FischMode::Cast);

        sim.step(&frame(actions::CANCEL));
        assert_eq!(sim.mode, FischMode::Dock);

        sim.step(&frame(actions::PAUSE));
        assert_eq!(sim.mode, FischMode::Pause);
        sim.step(&frame(actions::PAUSE));
        assert_eq!(sim.mode, FischMode::Dock, "the pause goes back to the dock");
    }

    #[test]
    fn a_catch_comes_back_to_the_dock() {
        let mut sim = FischSim::new(1);
        sim.mode = FischMode::CatchResult;
        sim.last_catch = Some("a carp".to_owned());

        sim.step(&frame(actions::CONFIRM));

        assert_eq!(sim.mode, FischMode::Dock);
    }

    #[test]
    fn ten_thousand_ticks_of_the_title_are_the_same_on_every_run() {
        // The determinism anchor of F1: the same seed and the same inputs
        // give the same hash, which is what the reel sim of F2 has to hold
        // over ten thousand ticks.
        let script: [u16; 12] = [
            actions::CONFIRM,
            actions::CAST,
            actions::CANCEL,
            actions::PAUSE,
            actions::PAUSE,
            actions::CAST,
            actions::CANCEL,
            actions::CONFIRM,
            0,
            0,
            actions::PAUSE,
            actions::CANCEL,
        ];
        let run = |seed: u64| {
            let mut sim = FischSim::new(seed);
            for step in 0..10_000 {
                let action = script[step % script.len()];
                sim.step(&frame(action));
            }
            let hash = sim.state_hash();
            hash.finish()
        };

        assert_eq!(run(777), run(777), "the same seed is the same run");
        assert_ne!(run(777), run(778), "another seed is another run");
    }
}
