//! Cheap 2D positional audio (stereo panning and linear distance attenuation).
//!
//! Computes pan (`-1.0..=1.0`) and gain (`0.0..=1.0`) from world-space
//! coordinates relative to the camera/listener (`docs/architecture.md` 12.2).

use gf_core::fixed::Vec2Fx;

const SUB_UNITS_PER_UNIT: f32 = 256.0;

/// Parameters controlling 2D stereo pan and distance falloff.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialAudioConfig {
    /// Distance (in world units) at which SFX attenuates to silence.
    pub max_distance: f32,
    /// Horizontal offset (in world units) that maps to full left/right pan.
    pub pan_spread: f32,
}

impl Default for SpatialAudioConfig {
    fn default() -> Self {
        Self {
            max_distance: 24.0,
            pan_spread: 12.0,
        }
    }
}

/// Returns `(pan, gain)` where `pan` is in `-1.0..=1.0` and `gain` is in `0.0..=1.0`.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn compute_pan_and_gain(
    listener: Vec2Fx,
    source: Vec2Fx,
    cfg: &SpatialAudioConfig,
) -> (f32, f32) {
    let scale = SUB_UNITS_PER_UNIT;
    let dx = (source.x - listener.x) as f32 / scale;
    let dy = (source.y - listener.y) as f32 / scale;
    let dist = (dx * dx + dy * dy).sqrt();

    let gain = if cfg.max_distance <= f32::EPSILON {
        1.0
    } else {
        (1.0 - (dist / cfg.max_distance)).clamp(0.0, 1.0)
    };

    let pan = if cfg.pan_spread <= f32::EPSILON {
        0.0
    } else {
        (dx / cfg.pan_spread).clamp(-1.0, 1.0)
    };

    (pan, gain)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listener_position_yields_center_and_full_gain() {
        let cfg = SpatialAudioConfig::default();
        let (pan, gain) = compute_pan_and_gain(Vec2Fx::ZERO, Vec2Fx::ZERO, &cfg);
        assert!(pan.abs() < f32::EPSILON);
        assert!((gain - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn far_right_source_pans_right_and_attenuates() {
        let cfg = SpatialAudioConfig::default();
        let (pan, gain) = compute_pan_and_gain(Vec2Fx::ZERO, Vec2Fx::new(12 * 256, 0), &cfg);
        assert!((pan - 1.0).abs() < f32::EPSILON);
        assert!((gain - 0.5).abs() < f32::EPSILON);

        let (_pan_far, gain_far) =
            compute_pan_and_gain(Vec2Fx::ZERO, Vec2Fx::new(30 * 256, 0), &cfg);
        assert!(gain_far.abs() < f32::EPSILON);
    }
}
