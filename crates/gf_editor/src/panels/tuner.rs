//! Live Glyphize & `GraphicsSettings` tuner panel + versioned preset save-back
//! (`docs/architecture.md` §13.5, `docs/formats/glyphize_preset.md`).

use std::path::{Path, PathBuf};

use gf_assets::{Versioned, read_versioned};
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::material::GlyphMode;
use gf_world::{CameraSnap, VsyncMode};
use serde::{Deserialize, Serialize};

use crate::command::{
    CommandStack, EditorCommandCtx, SetGlyphizeSettingsCmd, SetGraphicsSettingsCmd,
};
use crate::settings::write_ron_atomic;

/// Current version of [`GlyphizePresetFile`].
pub const GLYPHIZE_PRESET_VERSION: u32 = 1;

/// Versioned RON preset file for [`GlyphizeSettings`] (`*.glyphpreset.ron`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GlyphizePresetFile {
    /// Format version (`1`).
    pub version: u32,
    /// Fallback selection mode if a material does not override it.
    pub default_mode: GlyphMode,
    /// Global depth/material edge overlay toggle.
    pub global_edge_overlay: bool,
    /// Power curve applied to cell luma before ramp indexing.
    pub luma_curve: f32,
    /// Pixel sampling stride within a cell block (`1` = dense, `3` = sparse S2).
    pub sample_stride: u32,
    /// Edge strength threshold above which edge glyphs trigger.
    pub edge_threshold: f32,
    /// Weight of the luma gradient in `edge_strength`.
    pub edge_weight_luma: f32,
    /// Weight of material boundaries in `edge_strength`.
    pub edge_weight_material: f32,
    /// Weight of depth discontinuities in `edge_strength`.
    pub edge_weight_depth: f32,
    /// Score hysteresis threshold to suppress glyph shimmer.
    pub hysteresis: f32,
    /// Per-cell luma delta below which motion gating keeps the previous glyph.
    pub motion_luma_threshold: f32,
    /// Per-cell depth delta below which motion gating keeps the previous glyph.
    pub motion_depth_threshold: f32,
    /// Ordered dithering amplitude applied to luma before ramp selection.
    pub dither_strength: f32,
}

impl Default for GlyphizePresetFile {
    fn default() -> Self {
        Self::from_settings(&GlyphizeSettings::default())
    }
}

impl Versioned for GlyphizePresetFile {
    const VERSION: u32 = GLYPHIZE_PRESET_VERSION;
}

impl GlyphizePresetFile {
    /// Captures tunable fields from [`GlyphizeSettings`].
    #[must_use]
    pub const fn from_settings(s: &GlyphizeSettings) -> Self {
        Self {
            version: GLYPHIZE_PRESET_VERSION,
            default_mode: s.default_mode,
            global_edge_overlay: s.global_edge_overlay,
            luma_curve: s.luma_curve,
            sample_stride: s.sample_stride,
            edge_threshold: s.edge_threshold,
            edge_weight_luma: s.edge_weight_luma,
            edge_weight_material: s.edge_weight_material,
            edge_weight_depth: s.edge_weight_depth,
            hysteresis: s.hysteresis,
            motion_luma_threshold: s.motion_luma_threshold,
            motion_depth_threshold: s.motion_depth_threshold,
            dither_strength: s.dither_strength,
        }
    }

    /// Applies this preset onto `s`, preserving transient runtime fields (`time_secs`, `palette_colors`, etc.).
    pub fn apply_to(&self, s: &mut GlyphizeSettings) {
        s.default_mode = self.default_mode;
        s.global_edge_overlay = self.global_edge_overlay;
        s.luma_curve = self.luma_curve;
        s.sample_stride = self.sample_stride.max(1);
        s.edge_threshold = self.edge_threshold;
        s.edge_weight_luma = self.edge_weight_luma;
        s.edge_weight_material = self.edge_weight_material;
        s.edge_weight_depth = self.edge_weight_depth;
        s.hysteresis = self.hysteresis;
        s.motion_luma_threshold = self.motion_luma_threshold;
        s.motion_depth_threshold = self.motion_depth_threshold;
        s.dither_strength = self.dither_strength;
    }

    /// Saves this preset atomically as LF-normalized RON.
    ///
    /// # Errors
    ///
    /// Returns an error string if serialization or file writing fails.
    pub fn save_atomic(&self, path: &Path) -> Result<(), String> {
        write_ron_atomic(path, self)
    }

    /// Loads a preset through [`read_versioned`].
    ///
    /// # Errors
    ///
    /// Returns an error string if the file cannot be read or fails validation.
    pub fn load(path: &Path, strict: bool) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        read_versioned::<Self>(&bytes, path, &[], strict, &[]).map_err(|e| e.to_string())
    }
}

/// State for the Glyphize Tuner panel.
pub struct GlyphizeTunerPanel {
    /// Path used by Save/Load Preset buttons.
    pub preset_path: String,
    /// Last status or error message shown in the panel footer.
    pub status_message: Option<String>,
}

impl Default for GlyphizeTunerPanel {
    fn default() -> Self {
        Self {
            preset_path: "assets/presets/default.glyphpreset.ron".to_owned(),
            status_message: None,
        }
    }
}

impl GlyphizeTunerPanel {
    /// Draws the Glyphize Tuner panel inside `ui`.
    #[allow(clippy::too_many_lines)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &mut EditorCommandCtx<'_>,
        commands: &mut CommandStack,
        graphics_save_path: Option<&Path>,
    ) {
        let before_glyphize = *ctx.glyphize_settings;
        let before_graphics = ctx.graphics_settings.clone();
        let mut after_glyphize = before_glyphize;
        let mut after_graphics = before_graphics.clone();
        let mut changed_glyphize = false;
        let mut changed_graphics = false;
        let mut seal = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::CollapsingHeader::new("Glyph Selection")
                .default_open(true)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Default Mode:");
                        for (mode, label) in [
                            (GlyphMode::Ramp, "Ramp (A)"),
                            (GlyphMode::EdgeRamp, "EdgeRamp (B)"),
                            (GlyphMode::ShapeMatch, "ShapeMatch (C)"),
                        ] {
                            if ui
                                .selectable_value(&mut after_glyphize.default_mode, mode, label)
                                .changed()
                            {
                                changed_glyphize = true;
                                seal = true;
                            }
                        }
                    });
                    if ui
                        .checkbox(
                            &mut after_glyphize.global_edge_overlay,
                            "Global Edge Overlay (S1)",
                        )
                        .changed()
                    {
                        changed_glyphize = true;
                        seal = true;
                    }
                    let r_luma = ui.add(
                        egui::Slider::new(&mut after_glyphize.luma_curve, 0.25..=3.0)
                            .text("Luma Curve"),
                    );
                    if r_luma.changed() {
                        changed_glyphize = true;
                    }
                    seal |= r_luma.drag_stopped() || r_luma.lost_focus();

                    let r_stride = ui.add(
                        egui::Slider::new(&mut after_glyphize.sample_stride, 1..=4)
                            .text("Sample Stride (S2)"),
                    );
                    if r_stride.changed() {
                        changed_glyphize = true;
                    }
                    seal |= r_stride.drag_stopped() || r_stride.lost_focus();
                });

            egui::CollapsingHeader::new("Edges")
                .default_open(true)
                .show(ui, |ui| {
                    for (val, range, label) in [
                        (
                            &mut after_glyphize.edge_threshold,
                            0.01..=0.5,
                            "Edge Threshold",
                        ),
                        (
                            &mut after_glyphize.edge_weight_luma,
                            0.0..=2.0,
                            "Weight: Luma",
                        ),
                        (
                            &mut after_glyphize.edge_weight_material,
                            0.0..=2.0,
                            "Weight: Material",
                        ),
                        (
                            &mut after_glyphize.edge_weight_depth,
                            0.0..=2.0,
                            "Weight: Depth",
                        ),
                    ] {
                        let r = ui.add(egui::Slider::new(val, range).text(label));
                        if r.changed() {
                            changed_glyphize = true;
                        }
                        seal |= r.drag_stopped() || r.lost_focus();
                    }
                });

            egui::CollapsingHeader::new("Temporal Stability & Dithering")
                .default_open(true)
                .show(ui, |ui| {
                    let r_hyst = ui.add(
                        egui::Slider::new(&mut after_glyphize.hysteresis, 0.0..=0.5)
                            .text("Hysteresis (S8 default 0.15)"),
                    );
                    if r_hyst.changed() {
                        changed_glyphize = true;
                    }
                    seal |= r_hyst.drag_stopped() || r_hyst.lost_focus();

                    let r_dither = ui.add(
                        egui::Slider::new(&mut after_glyphize.dither_strength, 0.0..=0.25)
                            .text("Dither Strength"),
                    );
                    if r_dither.changed() {
                        changed_glyphize = true;
                    }
                    seal |= r_dither.drag_stopped() || r_dither.lost_focus();

                    ui.horizontal(|ui| {
                        ui.label("Camera Snap:");
                        for (snap, label) in [
                            (CameraSnap::None, "None"),
                            (CameraSnap::ToQuarter, "Quarter (S8)"),
                            (CameraSnap::ToCell, "Cell"),
                        ] {
                            if ui
                                .selectable_value(&mut after_graphics.camera_snap, snap, label)
                                .changed()
                            {
                                changed_graphics = true;
                                seal = true;
                            }
                        }
                    });
                    if ui.button("Reset Temporal History").clicked() {
                        after_glyphize.reset_history = true;
                        changed_glyphize = true;
                        seal = true;
                    }
                });

            egui::CollapsingHeader::new("Effects & Accessibility (GraphicsSettings)")
                .default_open(true)
                .show(ui, |ui| {
                    let r_glow = ui.add(
                        egui::Slider::new(&mut after_graphics.glow_strength, 0.0..=2.0)
                            .text("Glow Strength"),
                    );
                    if r_glow.changed() {
                        changed_graphics = true;
                    }
                    seal |= r_glow.drag_stopped() || r_glow.lost_focus();

                    let r_int = ui.add(
                        egui::Slider::new(&mut after_graphics.effects_intensity, 0.0..=2.0)
                            .text("Effects Intensity"),
                    );
                    if r_int.changed() {
                        changed_graphics = true;
                    }
                    seal |= r_int.drag_stopped() || r_int.lost_focus();

                    for (flag, label) in [
                        (&mut after_graphics.crt, "CRT Scanlines"),
                        (&mut after_graphics.reduce_motion, "Reduce Motion"),
                        (&mut after_graphics.high_contrast_ui, "High Contrast UI"),
                    ] {
                        if ui.checkbox(flag, label).changed() {
                            changed_graphics = true;
                            seal = true;
                        }
                    }

                    ui.horizontal(|ui| {
                        ui.label("VSync:");
                        for (vsync, label) in [
                            (VsyncMode::Fifo, "Fifo"),
                            (VsyncMode::Mailbox, "Mailbox"),
                            (VsyncMode::Immediate, "Immediate"),
                        ] {
                            if ui
                                .selectable_value(&mut after_graphics.vsync, vsync, label)
                                .changed()
                            {
                                changed_graphics = true;
                                seal = true;
                            }
                        }
                    });
                });

            ui.separator();
            ui.strong("Save / Load Assets");
            ui.horizontal(|ui| {
                ui.label("Preset:");
                ui.text_edit_singleline(&mut self.preset_path);
            });
            ui.horizontal(|ui| {
                if ui.button("Save Preset").clicked() {
                    let preset = GlyphizePresetFile::from_settings(&after_glyphize);
                    let path = PathBuf::from(&self.preset_path);
                    match preset.save_atomic(&path) {
                        Ok(()) => {
                            self.status_message = Some(format!("Saved {}", path.display()));
                        }
                        Err(e) => self.status_message = Some(format!("Save failed: {e}")),
                    }
                }
                if ui.button("Load Preset").clicked() {
                    let path = PathBuf::from(&self.preset_path);
                    match GlyphizePresetFile::load(&path, false) {
                        Ok(preset) => {
                            preset.apply_to(&mut after_glyphize);
                            changed_glyphize = true;
                            seal = true;
                            self.status_message = Some(format!("Loaded {}", path.display()));
                        }
                        Err(e) => self.status_message = Some(format!("Load failed: {e}")),
                    }
                }
                if let Some(gfx_path) = graphics_save_path
                    && ui.button("Save GraphicsSettings").clicked()
                {
                    match write_ron_atomic(gfx_path, &after_graphics) {
                        Ok(()) => {
                            self.status_message = Some(format!("Saved {}", gfx_path.display()));
                        }
                        Err(e) => self.status_message = Some(format!("Save failed: {e}")),
                    }
                }
            });
            if let Some(msg) = &self.status_message {
                ui.label(msg);
            }
        });

        if changed_glyphize {
            let cmd = SetGlyphizeSettingsCmd {
                before: before_glyphize,
                after: after_glyphize,
                epoch: commands.epoch(),
            };
            if let Err(err) = commands.execute(Box::new(cmd), ctx) {
                tracing::warn!(%err, "tuner glyphize edit failed");
            }
        }
        if changed_graphics {
            let cmd = SetGraphicsSettingsCmd {
                before: before_graphics,
                after: after_graphics,
                epoch: commands.epoch(),
            };
            if let Err(err) = commands.execute(Box::new(cmd), ctx) {
                tracing::warn!(%err, "tuner graphics edit failed");
            }
        }
        if seal {
            commands.seal_merge();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphize_preset_round_trips_through_read_versioned() {
        let settings = GlyphizeSettings {
            default_mode: GlyphMode::ShapeMatch,
            hysteresis: 0.22,
            sample_stride: 3,
            ..GlyphizeSettings::default()
        };

        let preset = GlyphizePresetFile::from_settings(&settings);
        let dir = std::env::temp_dir().join("gf_editor_preset_test");
        let path = dir.join("test.glyphpreset.ron");
        preset.save_atomic(&path).expect("save preset");

        let loaded = GlyphizePresetFile::load(&path, true).expect("strict load");
        assert_eq!(loaded, preset);

        let mut restored = GlyphizeSettings::default();
        loaded.apply_to(&mut restored);
        assert_eq!(restored.default_mode, GlyphMode::ShapeMatch);
        assert!((restored.hysteresis - 0.22).abs() < 1e-6);
        assert_eq!(restored.sample_stride, 3);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
