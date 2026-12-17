//! Presentation and accessibility settings for rendering.
//!
//! [`GraphicsSettings`] is a presentation resource (docs/architecture.md
//! appendix F). It is extracted into `RenderWorld` each frame and **must
//! never** participate in deterministic simulation or [`crate::state_hash`].

use std::any::Any;
use std::path::Path;

use bevy_ecs::prelude::Resource;
use gf_assets::{AssetError, AssetLoader, FileSource, Migration, Versioned, read_versioned};
use gf_cellgrid::color::Rgba8;
use gf_cellgrid::material::GlyphMode;
use gf_core::glam::UVec2;
use serde::{Deserialize, Serialize};

use crate::camera::{CAMERA_HYSTERESIS, CameraSnap};

/// Current version of the `*.gfx.ron` graphics settings format.
pub const GRAPHICS_SETTINGS_FILE_VERSION: u32 = 1;

/// Current version of the `*.water.ron` water settings format.
pub const WATER_SETTINGS_FILE_VERSION: u32 = 1;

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

/// A material that absorbs less of the water than the rest of the world.
///
/// The fish and the props of a scene are models, not the bed, and the plan
/// keeps them readable at depth: they take a fraction of the absorption
/// (45 % in the mockup, `docs/fisch_ascii_preview.html`). One exemption is
/// enough for the first biomes; the schema leaves room for more.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaterExemption {
    /// Which material, as the G-buffer holds it.
    pub material: u32,
    /// How much of the absorption it takes, out of one.
    pub factor: f32,
}

/// The look of a body of water (ADR 0009, the water of the fisch plan).
///
/// The water is not a surface that is drawn and blended: the G-buffer is
/// opaque, so a body of water is a post pass that shades what is below its
/// level. This is the data that pass shades with, and the schema is the
/// mockup's water keys (`docs/fisch_ascii_preview.html`, the `kA`, `kV`,
/// `water`, `sparkle`, `foam`, `mist`, `skyR`, `waterEmit` of `BIOMES`).
///
/// It is a resource of the world, the way [`GraphicsSettings`] is: a game
/// sets the one of the biome it is on, and the extract copies it into the
/// render world each frame. It never takes part in the simulation.
#[derive(Clone, Debug, PartialEq, Resource, Serialize, Deserialize)]
#[serde(default)]
pub struct WaterSettings {
    /// File format version when stored in RON.
    pub version: u32,
    /// How much the water absorbs over a unit of path through it (the
    /// mockup's `kA`): `1 - e^(-kA * path)` is how much of the colour is
    /// the water's own.
    pub absorption_k: f32,
    /// How fast the visibility falls over a unit of path (`kV`): the glyph
    /// opacity of a cell is scaled by `e^(-kV * path)`.
    pub visibility_k: f32,
    /// The colour the water absorbs toward, in sRGB.
    pub water_colour: Rgba8,
    /// The material that absorbs less than the rest, and by how much.
    pub exemption: Option<WaterExemption>,
    /// The colour of the sparkle glints on the surface.
    pub glint_colour: Rgba8,
    /// How strong the caustics are on the bed (`0.0` is off).
    pub caustics: f32,
    /// How strong the sparkle glints are (`0.0` is off).
    pub sparkle: f32,
    /// How strong the shoreline foam is (`0.0` is off).
    pub foam: f32,
    /// How much mist hangs over the water (`0.0` is off).
    pub mist: f32,
    /// What colour the mist is.
    pub mist_colour: Rgba8,
    /// The colour of the sky the surface reflects.
    pub sky_reflection: Rgba8,
    /// How much of the sky the surface reflects, out of one.
    pub sky_reflection_amount: f32,
    /// How much the water itself glows (`0.0` is off).
    pub water_emit: f32,
    /// Which material is the bed, for the caustics.
    pub bed_material: Option<u32>,
}

impl Default for WaterSettings {
    fn default() -> Self {
        Self {
            version: WATER_SETTINGS_FILE_VERSION,
            // The pond of the mockup: `kA 0.5`, `kV 0.32`, a teal water.
            absorption_k: 0.5,
            visibility_k: 0.32,
            water_colour: Rgba8::new(47, 163, 179, 255),
            exemption: None,
            glint_colour: Rgba8::new(255, 240, 200, 255),
            caustics: 0.0,
            sparkle: 0.0,
            foam: 0.0,
            mist: 0.0,
            mist_colour: Rgba8::WHITE,
            sky_reflection: Rgba8::new(255, 227, 189, 255),
            sky_reflection_amount: 0.0,
            water_emit: 0.0,
            bed_material: None,
        }
    }
}

impl WaterSettings {
    /// The pond of the fisch plan: the mockup's pond water, with the fish
    /// exempt from half of the absorption.
    #[must_use]
    pub fn pond() -> Self {
        Self {
            absorption_k: 0.5,
            visibility_k: 0.32,
            water_colour: Rgba8::new(47, 163, 179, 255),
            exemption: Some(WaterExemption {
                material: 5,
                factor: 0.45,
            }),
            ..Self::default()
        }
    }
}

impl Versioned for WaterSettings {
    const VERSION: u32 = WATER_SETTINGS_FILE_VERSION;
}

/// Asset loader for `*.water.ron` water settings files.
#[derive(Debug, Default)]
pub struct WaterSettingsLoader;

impl WaterSettingsLoader {
    /// Migration chain for water settings files (empty at v1).
    #[must_use]
    pub fn migrations() -> &'static [Migration] {
        &[]
    }
}

impl AssetLoader for WaterSettingsLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let settings: WaterSettings =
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

    #[test]
    fn the_water_settings_default_is_the_pond_of_the_mockup() {
        let s = WaterSettings::default();
        assert_eq!(s.version, WATER_SETTINGS_FILE_VERSION);
        assert!((s.absorption_k - 0.5).abs() < 1.0e-6);
        assert!((s.visibility_k - 0.32).abs() < 1.0e-6);
        assert_eq!(s.exemption, None, "nothing absorbs less by default");
        assert_eq!(s.caustics, 0.0);
        assert_eq!(s.bed_material, None);
    }

    #[test]
    fn the_pond_exempts_the_fish_from_half_of_the_absorption() {
        let pond = WaterSettings::pond();
        let exemption = pond.exemption.expect("the pond exempts a material");
        assert_eq!(exemption.material, 5);
        assert!((exemption.factor - 0.45).abs() < 1.0e-6);
    }

    #[test]
    fn the_water_settings_round_trip_through_read_versioned() {
        let original = WaterSettings {
            absorption_k: 1.05,
            visibility_k: 0.8,
            water_colour: Rgba8::new(92, 125, 59, 255),
            exemption: Some(WaterExemption {
                material: 5,
                factor: 0.45,
            }),
            sparkle: 0.4,
            mist: 0.55,
            bed_material: Some(2),
            ..Default::default()
        };
        let encoded = ron::ser::to_string_pretty(&original, ron::ser::PrettyConfig::default())
            .expect("serialize");
        let decoded: WaterSettings = read_versioned(
            encoded.as_bytes(),
            Path::new("test.water.ron"),
            WaterSettingsLoader::migrations(),
            true,
            &[],
        )
        .expect("deserialize");
        assert_eq!(original, decoded);
    }

    #[test]
    fn a_water_settings_file_of_an_unknown_version_is_refused() {
        let ron_text = "(version: 99, absorption_k: 1.0)";
        let err = read_versioned::<WaterSettings>(
            ron_text.as_bytes(),
            Path::new("test.water.ron"),
            WaterSettingsLoader::migrations(),
            true,
            &[],
        )
        .expect_err("a version the engine does not know is refused");
        assert!(err.to_string().contains("version"), "{err}");
    }

    #[test]
    fn mutating_water_settings_does_not_alter_sim_state_hash() {
        let mut world = World::new();
        let mut alloc = gf_sim::SimIdAllocator::new();
        let entity = crate::ecs::spawn(&mut world, &mut alloc);
        world
            .entity_mut(entity)
            .insert(Transform25::at(Vec2Fx::new(100, 200)));
        world.insert_resource(WaterSettings::default());
        let before = state_hash(&mut world);

        world.insert_resource(WaterSettings {
            absorption_k: 2.0,
            visibility_k: 1.5,
            exemption: Some(WaterExemption {
                material: 5,
                factor: 0.2,
            }),
            ..Default::default()
        });
        let after = state_hash(&mut world);
        assert_eq!(before, after);
    }
}
