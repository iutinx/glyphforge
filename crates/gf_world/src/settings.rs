//! Presentation and accessibility settings for rendering.
//!
//! [`GraphicsSettings`] is a presentation resource (docs/architecture.md
//! appendix F). It is extracted into `RenderWorld` each frame and **must
//! never** participate in deterministic simulation or [`crate::state_hash`].

use std::any::Any;
use std::path::Path;

use bevy_ecs::prelude::Resource;
use gf_assets::{AssetError, AssetLoader, FileSource, Migration, Versioned, read_versioned};
use gf_cellgrid::material::GlyphMode;
use gf_core::glam::UVec2;
use serde::{Deserialize, Serialize};

use crate::camera::{CAMERA_HYSTERESIS, CameraSnap};

/// Current version of the `*.gfx.ron` graphics settings format.
pub const GRAPHICS_SETTINGS_FILE_VERSION: u32 = 1;

/// Dithering mode applied before ramp indexing in glyphize.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum DitherMode {
    /// No dithering.
    None,
    /// Screen-space 4x4 ordered Bayer dithering.
    Ordered,
    /// World-anchored dithering (default; reduces shimmer under camera motion).
    #[default]
    WorldAnchored,
}

/// Swapchain presentation / vsync policy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum VsyncMode {
    /// Wait for vertical blank (supported everywhere).
    #[default]
    Fifo,
    /// Triple-buffered low-latency present without tearing where supported.
    Mailbox,
    /// No wait (lowest latency, may tear).
    Immediate,
}

/// Window fullscreen mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[non_exhaustive]
pub enum FullscreenMode {
    /// Standard resizable window.
    Windowed,
    /// Borderless fullscreen (default).
    #[default]
    Borderless,
    /// Exclusive fullscreen.
    Exclusive,
}

/// Runtime presentation and accessibility settings (docs/architecture.md appendix F).
#[derive(Clone, Debug, PartialEq, Resource, Serialize, Deserialize)]
#[serde(default)]
pub struct GraphicsSettings {
    /// File format version when stored in RON.
    pub version: u32,
    /// World cell size in logical pixels (default `6x12`).
    pub world_cell_px: UVec2,
    /// UI cell size in logical pixels (default `10x20`, floor enforced).
    pub ui_cell_px: UVec2,
    /// Optional global glyphize mode override (`None` = per-material mode).
    pub glyphize_mode: Option<GlyphMode>,
    /// G-buffer supersample factor (default `1`, settled by Spike S1).
    pub supersample: u8,
    /// Score hysteresis threshold (default `0.15`, settled by Spike S8).
    pub hysteresis: f32,
    /// Dithering mode before ramp indexing.
    pub dither: DitherMode,
    /// Optional global palette quantization asset ID.
    pub palette_quant: Option<String>,
    /// Camera snapping policy (default `ToQuarter`, settled by Spike S8).
    pub camera_snap: CameraSnap,
    /// Bloom/glow strength multiplier (`0.0..=2.0`, default `0.6`).
    pub glow_strength: f32,
    /// Global intensity multiplier for all optional effects (`0.0..=1.0`, default `1.0`).
    pub effects_intensity: f32,
    /// Optional CRT post-processing (scanlines, curvature, aberration; default `false`).
    pub crt: bool,
    /// Accessibility toggle: disables screen shake, cell wave, particles, and shimmer.
    pub reduce_motion: bool,
    /// Accessibility toggle: selects high-contrast UI styling.
    pub high_contrast_ui: bool,
    /// Swapchain vsync mode.
    pub vsync: VsyncMode,
    /// Window fullscreen mode.
    pub fullscreen: FullscreenMode,
}

impl Default for GraphicsSettings {
    fn default() -> Self {
        Self {
            version: GRAPHICS_SETTINGS_FILE_VERSION,
            world_cell_px: UVec2::new(6, 12),
            ui_cell_px: UVec2::new(10, 20),
            glyphize_mode: None,
            supersample: 1,
            hysteresis: CAMERA_HYSTERESIS,
            dither: DitherMode::WorldAnchored,
            palette_quant: None,
            camera_snap: CameraSnap::ToQuarter,
            glow_strength: 0.6,
            effects_intensity: 1.0,
            crt: false,
            reduce_motion: false,
            high_contrast_ui: false,
            vsync: VsyncMode::Fifo,
            fullscreen: FullscreenMode::Borderless,
        }
    }
}

impl GraphicsSettings {
    /// Effective glow strength after clamping and scaling by `effects_intensity`.
    #[must_use]
    pub fn effective_glow(&self) -> f32 {
        self.glow_strength.clamp(0.0, 2.0) * self.effects_intensity.clamp(0.0, 1.0)
    }

    /// Effective motion-effect multiplier (`0.0` when `reduce_motion` is enabled).
    #[must_use]
    pub fn effective_motion_intensity(&self) -> f32 {
        if self.reduce_motion {
            0.0
        } else {
            self.effects_intensity.clamp(0.0, 1.0)
        }
    }
}

impl Versioned for GraphicsSettings {
    const VERSION: u32 = GRAPHICS_SETTINGS_FILE_VERSION;
}

/// Asset loader for `*.gfx.ron` graphics settings files.
#[derive(Debug, Default)]
pub struct GraphicsSettingsLoader;

impl GraphicsSettingsLoader {
    /// Migration chain for graphics settings files (empty at v1).
    #[must_use]
    pub fn migrations() -> &'static [Migration] {
        &[]
    }
}

impl AssetLoader for GraphicsSettingsLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let settings: GraphicsSettings =
            read_versioned(bytes, path, Self::migrations(), files.is_strict(), &[])?;
        Ok(Box::new(settings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::Transform25;
    use crate::ecs::World;
    use crate::hash::state_hash;
    use gf_core::fixed::Vec2Fx;

    #[test]
    fn defaults_match_spike_verdicts_and_appendix_f() {
        let s = GraphicsSettings::default();
        assert_eq!(s.world_cell_px, UVec2::new(6, 12));
        assert_eq!(s.ui_cell_px, UVec2::new(10, 20));
        assert_eq!(s.supersample, 1);
        assert!((s.hysteresis - 0.15).abs() < 1e-6);
        assert_eq!(s.camera_snap, CameraSnap::ToQuarter);
        assert!((s.glow_strength - 0.6).abs() < 1e-6);
        assert!((s.effects_intensity - 1.0).abs() < 1e-6);
        assert!(!s.crt);
        assert!(!s.reduce_motion);
        assert!(!s.high_contrast_ui);
        assert_eq!(s.vsync, VsyncMode::Fifo);
    }

    #[test]
    fn reduce_motion_zeroes_motion_intensity_without_zeroing_glow() {
        let s = GraphicsSettings {
            reduce_motion: true,
            glow_strength: 1.0,
            effects_intensity: 0.8,
            ..Default::default()
        };
        assert_eq!(s.effective_motion_intensity(), 0.0);
        assert!((s.effective_glow() - 0.8).abs() < 1e-6);
    }

    #[test]
    fn ron_round_trip_through_read_versioned() {
        let original = GraphicsSettings {
            crt: true,
            reduce_motion: true,
            glow_strength: 1.25,
            vsync: VsyncMode::Immediate,
            ..Default::default()
        };
        let encoded = ron::ser::to_string_pretty(&original, ron::ser::PrettyConfig::default())
            .expect("serialize");
        let decoded: GraphicsSettings = read_versioned(
            encoded.as_bytes(),
            Path::new("test.gfx.ron"),
            GraphicsSettingsLoader::migrations(),
            true,
            &[],
        )
        .expect("deserialize");
        assert_eq!(original, decoded);
    }

    #[test]
    fn mutating_graphics_settings_does_not_alter_sim_state_hash() {
        let mut world = World::new();
        let mut alloc = gf_sim::SimIdAllocator::new();
        let entity = crate::ecs::spawn(&mut world, &mut alloc);
        world
            .entity_mut(entity)
            .insert(Transform25::at(Vec2Fx::new(100, 200)));
        world.insert_resource(GraphicsSettings::default());
        let before = state_hash(&mut world);

        world.insert_resource(GraphicsSettings {
            crt: true,
            reduce_motion: true,
            glow_strength: 2.0,
            effects_intensity: 0.25,
            vsync: VsyncMode::Immediate,
            ..Default::default()
        });
        let after = state_hash(&mut world);
        assert_eq!(before, after);
    }
}
