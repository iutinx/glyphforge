//! Fixed timestep, sim schedule, deterministic RNG, hashing, replay.
//!
//! Layer L2 (docs/architecture.md section 4.3).
//!
//! Owns: the fixed-timestep driver, sim schedule definitions, `SimInput` and
//! the plain-data `ActionFrame` it contains (defined here so that the higher
//! layer `gf_input` can produce it without a dependency cycle), deterministic
//! RNG streams, state hashing, replay recording and playback, and snapshot
//! traits.
//!
//! Exposes: `SimClock`, `SimSchedule`, `SimInput`, `ActionFrame`, `Replay`,
//! `StateHash`.
//!
//! Must not: import `gf_render`, `gf_gpu`, `gf_ui`, `gf_audio` or platform
//! window/input types.
