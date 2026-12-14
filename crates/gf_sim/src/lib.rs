//! Fixed timestep, sim schedule, deterministic RNG, hashing, replay.
//!
//! Layer L2 (docs/architecture.md section 4.3).
//!
//! Owns: the fixed-timestep driver, the sim schedule definitions, the
//! `SimInput` and the plain-data `ActionFrame` it contains (defined here
//! so that the higher layer `gf_input` can produce it without a
//! dependency cycle), deterministic RNG streams, state hashing, replay
//! recording and playback, and snapshot traits.
//!
//! Exposes: `SimClock`, `SimSchedule`, `SimInput`, `ActionFrame`, `Replay`,
//! `StateHash`.
//!
//! Must not: import `gf_render`, `gf_gpu`, `gf_ui`, `gf_audio` or platform
//! window/input types.
//!
//! # Determinism
//!
//! Everything here is deterministic by construction (docs/architecture.md
//! 6.2): the simulation counts ticks and never reads a clock, the order of
//! the systems is the order they were added in, and the hash of the state
//! is taken over the components in a canonical order. The randomness is
//! `gf_core::random::SimRng`, whose streams are named, so that a new
//! system does not change the outcomes of the old ones.

pub mod clock;
pub mod hash;
pub mod ids;
pub mod input;
pub mod replay;
pub mod schedule;
pub mod snapshot;

pub use clock::{MAX_FRAME_DELTA, MAX_SIM_STEPS_PER_FRAME, SimClock};
pub use hash::StateHash;
pub use ids::SimIdAllocator;
pub use input::{ActionFrame, SimCommand, SimInput};
pub use replay::{REPLAY_FILE_VERSION, Replay};
pub use schedule::{SimSchedule, SimStage, SimSystem};
pub use snapshot::{SAVE_FILE_VERSION, SaveContainer, SaveHeader, SimSnapshot, SnapshotError};

pub use gf_core::time::{DEFAULT_SIM_HZ, Tick};
