//! Headless harness, golden cell-buffer comparison, replay assertions.
//!
//! Layer L6 (docs/architecture.md section 4.3). It sits above the app,
//! because it drives it.
//!
//! Owns: the headless app builder, the deterministic stepping helpers,
//! the golden cell-buffer comparison, the snapshot (text) helpers, the
//! replay assertions.
//!
//! # The shape of the layer
//!
//! - [`harness`] is a run of a game without a window: the same app, the
//!   same stages and the same clock, but with no screen. It collects the
//!   hash of every tick, which is what a determinism test compares.
//! - [`golden`] is the golden form of a picture: the cells as text, so
//!   that a difference is a difference in a file and can be read.
//!
//! The recipe of the determinism test is in docs/architecture.md 15.4:
//! a replay is played twice, the two runs are the same, and they are the
//! ones the replay says.

pub mod golden;
pub mod harness;

pub use golden::{cells_text, difference, same_cells};
pub use harness::{Headless, ReplayError};

pub use gf_sim::hash::StateHash;
pub use gf_sim::replay::Replay;
