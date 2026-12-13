//! Mixer tracks and volume settings (`docs/architecture.md` 12.2).

use serde::{Deserialize, Serialize};

/// Logical mixer buses for the audio engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioTrack {
    /// Master output bus.
    Master,
    /// Background music bus (supports crossfades and looping).
    Music,
    /// World sound effects bus (supports 2D positional pan/attenuation).
    Sfx,
    /// Non-spatial UI feedback sounds.
    Ui,
    /// Environmental / ambient loops.
    Ambient,
}

/// Persistent per-track volume settings (`0.0..=1.0`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    /// Master volume (`0.0..=1.0`).
    pub master: f32,
    /// Music bus volume (`0.0..=1.0`).
    pub music: f32,
    /// SFX bus volume (`0.0..=1.0`).
    pub sfx: f32,
    /// UI bus volume (`0.0..=1.0`).
    pub ui: f32,
    /// Ambient bus volume (`0.0..=1.0`).
    pub ambient: f32,
    /// Global mute toggle.
    pub muted: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            master: 1.0,
            music: 0.75,
            sfx: 1.0,
            ui: 0.9,
            ambient: 0.7,
            muted: false,
        }
    }
}

impl AudioSettings {
    /// Gets the linear volume (`0.0..=1.0`) for `track`.
    #[must_use]
    pub const fn volume(&self, track: AudioTrack) -> f32 {
        match track {
            AudioTrack::Master => self.master,
            AudioTrack::Music => self.music,
            AudioTrack::Sfx => self.sfx,
            AudioTrack::Ui => self.ui,
            AudioTrack::Ambient => self.ambient,
        }
    }

    /// Sets the linear volume (`0.0..=1.0`) for `track`.
    pub fn set_volume(&mut self, track: AudioTrack, volume: f32) {
        let clamped = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            0.0
        };
        match track {
            AudioTrack::Master => self.master = clamped,
            AudioTrack::Music => self.music = clamped,
            AudioTrack::Sfx => self.sfx = clamped,
            AudioTrack::Ui => self.ui = clamped,
            AudioTrack::Ambient => self.ambient = clamped,
        }
    }

    /// Computes effective linear gain for `track` including `master` and `muted`.
    #[must_use]
    pub fn effective_gain(&self, track: AudioTrack) -> f32 {
        if self.muted {
            return 0.0;
        }
        match track {
            AudioTrack::Master => self.master.clamp(0.0, 1.0),
            _ => (self.master * self.volume(track)).clamp(0.0, 1.0),
        }
    }
}

/// Converts a linear gain (`0.0..=1.0`) to decibels (`-60.0..=0.0`).
#[must_use]
pub fn linear_to_db(linear: f32) -> f32 {
    if !linear.is_finite() || linear <= 0.001 {
        return -60.0;
    }
    let db = 20.0 * linear.clamp(0.001, 1.0).log10();
    db.clamp(-60.0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_clamping_and_mute_work() {
        let mut settings = AudioSettings::default();
        settings.set_volume(AudioTrack::Sfx, 1.5);
        assert!((settings.volume(AudioTrack::Sfx) - 1.0).abs() < f32::EPSILON);

        settings.set_volume(AudioTrack::Master, 0.5);
        assert!((settings.effective_gain(AudioTrack::Sfx) - 0.5).abs() < f32::EPSILON);

        settings.muted = true;
        assert!((settings.effective_gain(AudioTrack::Sfx)).abs() < f32::EPSILON);
    }

    #[test]
    fn linear_to_db_bounds() {
        assert!((linear_to_db(0.0) + 60.0).abs() < f32::EPSILON);
        assert!((linear_to_db(1.0)).abs() < f32::EPSILON);
        assert!(linear_to_db(0.5) < -5.0 && linear_to_db(0.5) > -7.0);
    }
}
