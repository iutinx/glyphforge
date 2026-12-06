//! Audio wrapper: sounds, music, mixer tracks, events.
//!
//! Layer L4 (docs/architecture.md section 4.3).
//!
//! Owns: the kira wrapper, sound and music assets, mixer tracks and
//! `AudioEvent` handling.
//!
//! Must not: be required by the sim. The sim emits events and audio listens
//! to them in the frame schedule.
