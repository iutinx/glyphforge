//! Audio wrapper: sounds, music, mixer tracks, events.
//!
//! Layer L4 (`docs/architecture.md` section 4.3, 12.2).
//!
//! Owns: the `kira` wrapper, mixer tracks, 2D positional pan/attenuation,
//! and [`AudioEvent`] handling.
//!
//! Must not: be required by the sim. The sim emits events and audio listens
//! to them in the frame schedule.

pub mod backend;
pub mod events;
pub mod spatial;
pub mod synth;
pub mod tracks;

pub use backend::{AudioEngine, AudioError};
pub use events::{AudioEvent, AudioEventQueue};
pub use spatial::{SpatialAudioConfig, compute_pan_and_gain};
pub use synth::{SYNTH_SAMPLE_RATE, encode_wav_mono_16, synth_arpeggio_loop_wav, synth_tone_wav};
pub use tracks::{AudioSettings, AudioTrack, linear_to_db};
