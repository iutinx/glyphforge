//! `kira` audio backend wrapper with fail-soft headless fallback.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::time::Duration;

use gf_core::fixed::Vec2Fx;
use kira::sound::static_sound::{StaticSoundData, StaticSoundHandle};
use kira::track::{TrackBuilder, TrackHandle};
use kira::{AudioManager, AudioManagerSettings, Decibels, DefaultBackend, Panning, Tween};
use thiserror::Error;

use crate::events::AudioEvent;
use crate::spatial::{SpatialAudioConfig, compute_pan_and_gain};
use crate::tracks::{AudioSettings, AudioTrack, linear_to_db};

/// Errors returned when decoding or loading audio clips.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum AudioError {
    /// Failed to decode audio bytes into a playable clip.
    #[error("failed to decode audio clip `{key}`: {message}")]
    Decode {
        /// Sound bank key.
        key: String,
        /// Underlying decoder error.
        message: String,
    },
}

struct ActiveBackend {
    manager: AudioManager<DefaultBackend>,
    music_track: TrackHandle,
    sfx_track: TrackHandle,
    ui_track: TrackHandle,
    current_music: Option<(String, StaticSoundHandle)>,
}

/// Fail-soft audio engine wrapping `kira`.
///
/// When no audio device is available (e.g. headless CI runners), `AudioEngine`
/// degrades to a silent no-op after logging a single warning.
pub struct AudioEngine {
    backend: Option<ActiveBackend>,
    clips: BTreeMap<String, StaticSoundData>,
    settings: AudioSettings,
    spatial: SpatialAudioConfig,
}

impl std::fmt::Debug for AudioEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioEngine")
            .field("active", &self.backend.is_some())
            .field("clips", &self.clips.len())
            .field("settings", &self.settings)
            .field("spatial", &self.spatial)
            .finish()
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioEngine {
    /// Initializes the audio device, falling back to silent mode on failure.
    #[must_use]
    pub fn new() -> Self {
        let backend = match AudioManager::<DefaultBackend>::new(AudioManagerSettings::default()) {
            Ok(mut manager) => {
                let music_track = manager.add_sub_track(TrackBuilder::default()).ok();
                let sfx_track = manager.add_sub_track(TrackBuilder::default()).ok();
                let ui_track = manager.add_sub_track(TrackBuilder::default()).ok();
                if let (Some(music_track), Some(sfx_track), Some(ui_track)) =
                    (music_track, sfx_track, ui_track)
                {
                    Some(ActiveBackend {
                        manager,
                        music_track,
                        sfx_track,
                        ui_track,
                        current_music: None,
                    })
                } else {
                    tracing::warn!("failed to create kira mixer sub-tracks; running silent");
                    None
                }
            }
            Err(error) => {
                tracing::warn!("audio device unavailable (running silent): {error}");
                None
            }
        };

        Self {
            backend,
            clips: BTreeMap::new(),
            settings: AudioSettings::default(),
            spatial: SpatialAudioConfig::default(),
        }
    }

    /// Creates a silent audio engine without opening a hardware device (for tests).
    #[must_use]
    pub fn headless() -> Self {
        Self {
            backend: None,
            clips: BTreeMap::new(),
            settings: AudioSettings::default(),
            spatial: SpatialAudioConfig::default(),
        }
    }

    /// Returns `true` if a live `kira` audio device is active.
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.backend.is_some()
    }

    /// Returns the current [`AudioSettings`].
    #[must_use]
    pub const fn settings(&self) -> &AudioSettings {
        &self.settings
    }

    /// Registers an in-memory encoded audio clip (WAV/OGG/FLAC/MP3) under `key`.
    ///
    /// # Errors
    ///
    /// Returns [`AudioError::Decode`] if `kira` cannot decode `bytes`.
    pub fn register_clip_bytes(
        &mut self,
        key: impl Into<String>,
        bytes: Vec<u8>,
    ) -> Result<(), AudioError> {
        let key = key.into();
        let data =
            StaticSoundData::from_cursor(Cursor::new(bytes)).map_err(|e| AudioError::Decode {
                key: key.clone(),
                message: e.to_string(),
            })?;
        self.clips.insert(key, data);
        Ok(())
    }

    /// Registers a pre-built [`StaticSoundData`] clip directly (e.g. procedural synth tones).
    pub fn register_sound_data(&mut self, key: impl Into<String>, data: StaticSoundData) {
        self.clips.insert(key.into(), data);
    }

    /// Processes a batch of [`AudioEvent`]s relative to `listener_pos`.
    pub fn process_events(&mut self, events: &[AudioEvent], listener_pos: Vec2Fx) {
        for event in events {
            match event {
                AudioEvent::PlaySfx {
                    key,
                    world_pos,
                    volume,
                } => self.play_sfx(key, *world_pos, *volume, listener_pos),
                AudioEvent::PlayUi { key, volume } => self.play_ui(key, *volume),
                AudioEvent::PlayMusic {
                    key,
                    fade_in_secs,
                    looping,
                } => self.play_music(key, *fade_in_secs, *looping),
                AudioEvent::StopMusic { fade_out_secs } => self.stop_music(*fade_out_secs),
                AudioEvent::SetTrackVolume { track, volume } => {
                    self.settings.set_volume(*track, *volume);
                    self.sync_track_volumes();
                }
                AudioEvent::SetMuted { muted } => {
                    self.settings.muted = *muted;
                    self.sync_track_volumes();
                }
            }
        }
    }

    fn sync_track_volumes(&mut self) {
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        let master_db = Decibels(linear_to_db(if self.settings.muted {
            0.0
        } else {
            self.settings.master
        }));
        let music_db = Decibels(linear_to_db(self.settings.volume(AudioTrack::Music)));
        let sfx_db = Decibels(linear_to_db(self.settings.volume(AudioTrack::Sfx)));
        let ui_db = Decibels(linear_to_db(self.settings.volume(AudioTrack::Ui)));
        let tween = Tween::default();
        backend.manager.main_track().set_volume(master_db, tween);
        backend.music_track.set_volume(music_db, tween);
        backend.sfx_track.set_volume(sfx_db, tween);
        backend.ui_track.set_volume(ui_db, tween);
    }

    fn play_sfx(&mut self, key: &str, world_pos: Option<Vec2Fx>, volume: f32, listener: Vec2Fx) {
        let Some(clip) = self.clips.get(key) else {
            return;
        };
        let (pan, dist_gain) = match world_pos {
            Some(pos) => compute_pan_and_gain(listener, pos, &self.spatial),
            None => (0.0, 1.0),
        };
        let final_gain = (volume.clamp(0.0, 1.0) * dist_gain).clamp(0.0, 1.0);
        if final_gain <= 0.001 {
            return;
        }
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        let mut sound = clip.clone();
        sound = sound.volume(Decibels(linear_to_db(final_gain)));
        sound = sound.panning(Panning(pan));
        if let Err(error) = backend.sfx_track.play(sound) {
            tracing::debug!("failed to play sfx `{key}`: {error}");
        }
    }

    fn play_ui(&mut self, key: &str, volume: f32) {
        let Some(clip) = self.clips.get(key) else {
            return;
        };
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        let sound = clip
            .clone()
            .volume(Decibels(linear_to_db(volume.clamp(0.0, 1.0))));
        if let Err(error) = backend.ui_track.play(sound) {
            tracing::debug!("failed to play ui sound `{key}`: {error}");
        }
    }

    fn play_music(&mut self, key: &str, fade_in_secs: f32, looping: bool) {
        let Some(clip) = self.clips.get(key) else {
            return;
        };
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        if let Some((active_key, mut active_handle)) = backend.current_music.take() {
            if active_key == key {
                backend.current_music = Some((active_key, active_handle));
                return;
            }
            let fade_out = Tween {
                duration: Duration::from_secs_f32(fade_in_secs.max(0.05)),
                ..Tween::default()
            };
            active_handle.stop(fade_out);
        }

        let mut sound = clip.clone();
        if looping {
            sound = sound.loop_region(..);
        }
        sound = sound.fade_in_tween(Tween {
            duration: Duration::from_secs_f32(fade_in_secs.max(0.0)),
            ..Tween::default()
        });
        if let Ok(handle) = backend.music_track.play(sound) {
            backend.current_music = Some((key.to_string(), handle));
        }
    }

    fn stop_music(&mut self, fade_out_secs: f32) {
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        if let Some((_, mut handle)) = backend.current_music.take() {
            handle.stop(Tween {
                duration: Duration::from_secs_f32(fade_out_secs.max(0.0)),
                ..Tween::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headless_engine_handles_events_silently() {
        let mut engine = AudioEngine::headless();
        assert!(!engine.is_active());
        engine.process_events(
            &[
                AudioEvent::SetTrackVolume {
                    track: AudioTrack::Music,
                    volume: 0.4,
                },
                AudioEvent::PlaySfx {
                    key: "missing".to_string(),
                    world_pos: Some(Vec2Fx::ZERO),
                    volume: 1.0,
                },
                AudioEvent::SetMuted { muted: true },
            ],
            Vec2Fx::ZERO,
        );
        assert!((engine.settings().volume(AudioTrack::Music) - 0.4).abs() < f32::EPSILON);
        assert!(engine.settings().muted);
    }
}
