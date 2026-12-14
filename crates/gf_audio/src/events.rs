//! Audio events emitted by gameplay/UI and consumed on the frame schedule.

use gf_core::fixed::Vec2Fx;

use crate::tracks::AudioTrack;

/// Event queued by simulation or UI systems for the audio engine.
#[derive(Clone, Debug, PartialEq)]
pub enum AudioEvent {
    /// Plays a sound effect on the `Sfx` bus, optionally positioned in 2.5D world space.
    PlaySfx {
        /// Sound asset key in the sound bank.
        key: String,
        /// Optional world position for 2D stereo panning and distance attenuation.
        world_pos: Option<Vec2Fx>,
        /// Per-playback linear volume multiplier (`0.0..=1.0`).
        volume: f32,
    },
    /// Plays a UI sound effect on the `Ui` bus.
    PlayUi {
        /// Sound asset key in the sound bank.
        key: String,
        /// Per-playback linear volume multiplier (`0.0..=1.0`).
        volume: f32,
    },
    /// Crossfades or starts background music on the `Music` bus.
    PlayMusic {
        /// Music asset key in the sound bank.
        key: String,
        /// Fade-in duration in seconds.
        fade_in_secs: f32,
        /// Whether the track loops.
        looping: bool,
    },
    /// Fades out and stops the currently playing music track.
    StopMusic {
        /// Fade-out duration in seconds.
        fade_out_secs: f32,
    },
    /// Updates a mixer track's linear volume (`0.0..=1.0`).
    SetTrackVolume {
        /// Target mixer bus.
        track: AudioTrack,
        /// New linear volume (`0.0..=1.0`).
        volume: f32,
    },
    /// Toggles global mute.
    SetMuted {
        /// Whether all audio is muted.
        muted: bool,
    },
}

/// Frame-level queue of pending [`AudioEvent`]s.
#[derive(Clone, Debug, Default)]
pub struct AudioEventQueue {
    events: Vec<AudioEvent>,
}

impl AudioEventQueue {
    /// Creates an empty audio event queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Enqueues an [`AudioEvent`].
    pub fn push(&mut self, event: AudioEvent) {
        self.events.push(event);
    }

    /// Drains all queued events in FIFO order.
    pub fn drain(&mut self) -> Vec<AudioEvent> {
        std::mem::take(&mut self.events)
    }

    /// Returns the number of queued events.
    #[must_use]
    pub fn len(&self) -> usize {
        self.events.len()
    }

    /// Returns `true` if no events are queued.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}
