//! Trauma-based cosmetic screen shake (`docs/architecture.md` §8.8).
//!
//! Driven by [`RenderRng`] and applied only to the world layer's
//! `LayerUniforms::origin_px` and `FreeGlyphPass`, never to protected UI layers.

use gf_core::glam::IVec2;
use gf_core::random::RenderRng;
use gf_world::settings::GraphicsSettings;

/// Trauma-based screen shake controller.
#[derive(Clone, Debug)]
pub struct ScreenShake {
    trauma: f32,
    decay_per_sec: f32,
    max_offset_px: f32,
    rng: RenderRng,
}

impl Default for ScreenShake {
    fn default() -> Self {
        Self::new(0x7368_616b_655f_726e)
    }
}

impl ScreenShake {
    /// Creates a new screen-shake controller seeded with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            trauma: 0.0,
            decay_per_sec: 1.8,
            max_offset_px: 12.0,
            rng: RenderRng::from_seed(seed),
        }
    }

    /// Adds trauma in `[0.0, 1.0]`, clamped at `1.0`.
    pub fn add_trauma(&mut self, amount: f32) {
        self.trauma = (self.trauma + amount.max(0.0)).clamp(0.0, 1.0);
    }

    /// Current trauma level in `[0.0, 1.0]`.
    #[must_use]
    pub const fn trauma(&self) -> f32 {
        self.trauma
    }

    /// Advances shake decay by `dt_secs` and returns the pixel offset for this frame.
    ///
    /// Strictly returns `IVec2::ZERO` when `settings.reduce_motion` is enabled
    /// or `settings.effects_intensity` is zero.
    #[allow(clippy::cast_possible_truncation)]
    pub fn step(&mut self, dt_secs: f32, settings: &GraphicsSettings) -> IVec2 {
        self.trauma = (self.trauma - self.decay_per_sec * dt_secs.max(0.0)).max(0.0);
        let motion = settings.effective_motion_intensity();
        if motion <= 1e-4 || self.trauma <= 1e-4 {
            return IVec2::ZERO;
        }
        let mag = self.trauma * self.trauma * self.max_offset_px * motion;
        let ox = (self.rng.range_f32(-1.0, 1.0) * mag).round() as i32;
        let oy = (self.rng.range_f32(-1.0, 1.0) * mag).round() as i32;
        IVec2::new(ox, oy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduce_motion_forces_zero_shake_offset() {
        let mut shake = ScreenShake::new(7);
        shake.add_trauma(1.0);
        let reduced = GraphicsSettings {
            reduce_motion: true,
            ..Default::default()
        };
        assert_eq!(shake.step(0.016, &reduced), IVec2::ZERO);
    }

    #[test]
    fn trauma_decays_to_zero() {
        let mut shake = ScreenShake::new(7);
        shake.add_trauma(0.5);
        let active = GraphicsSettings::default();
        let _ = shake.step(1.0, &active);
        assert_eq!(shake.trauma(), 0.0);
        assert_eq!(shake.step(0.016, &active), IVec2::ZERO);
    }
}
