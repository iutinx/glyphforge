//! Live Glyph Material Editor with `reference_glyphize` test-strip preview
//! and atomic `.glyphmat.ron` save-back (`docs/architecture.md` §13.5).

use std::collections::BTreeMap;
use std::path::PathBuf;

use gf_cellgrid::atlas::AtlasAsset;
use gf_cellgrid::color::Rgba8;
use gf_cellgrid::glyphize::{GlyphizeInputs, GlyphizeSettings, reference_glyphize};
use gf_cellgrid::material::{
    BgRule, FgRule, GLYPH_MATERIAL_FILE_VERSION, GlyphMaterialAsset, GlyphMaterialFile, GlyphMode,
};
use gf_cellgrid::rasterize;

use crate::command::{CommandStack, EditMaterialCmd, EditorCommandCtx};
use crate::settings::write_ron_atomic;

/// Max candidates supported by `GpuMaterial` (`gf_render::MAX_CANDIDATES`).
const MAX_CANDIDATES_DISPLAY: usize = 32;

/// Interactive Glyph Material Editor panel.
#[derive(Default)]
pub struct MaterialEditorPanel {
    /// Currently selected material ID.
    pub selected_id: Option<String>,
    /// Cached test-strip preview texture.
    preview_tex: Option<egui::TextureHandle>,
    /// Snapshot of the last material + atlas key used to build `preview_tex`.
    last_preview_key: Option<(String, GlyphMaterialFile)>,
    /// Status or error message after Save.
    pub status_message: Option<String>,
}

impl MaterialEditorPanel {
    /// Draws the Glyph Material Editor inside `ui`.
    ///
    /// Returns `Some(updated_file)` whenever the material was edited so the caller
    /// can upload the updated material table to the live renderer immediately.
    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        materials: &BTreeMap<String, (PathBuf, GlyphMaterialFile)>,
        atlas: Option<&AtlasAsset>,
        picked_char: Option<char>,
        ctx: &mut EditorCommandCtx<'_>,
        commands: &mut CommandStack,
    ) -> Option<GlyphMaterialFile> {
        if materials.is_empty() {
            ui.label("No glyph materials loaded.");
            return None;
        }

        if self
            .selected_id
            .as_ref()
            .is_none_or(|id| !materials.contains_key(id))
        {
            self.selected_id = materials.keys().next().cloned();
        }
        let selected_id = self.selected_id.clone()?;

        let mut updated_out: Option<GlyphMaterialFile> = None;

        ui.horizontal(|ui| {
            ui.label("Material:");
            egui::ComboBox::from_id_salt("mat_editor_select")
                .selected_text(&selected_id)
                .show_ui(ui, |ui| {
                    for id in materials.keys() {
                        let dirty_mark = if ctx.dirty_materials.contains(id) {
                            "*"
                        } else {
                            ""
                        };
                        ui.selectable_value(
                            &mut self.selected_id,
                            Some(id.clone()),
                            format!("{id}{dirty_mark}"),
                        );
                    }
                });

            if let Some((path, file)) = materials.get(&selected_id)
                && ui.button("Save (.glyphmat.ron)").clicked()
            {
                let mut to_save = file.clone();
                to_save.version = GLYPH_MATERIAL_FILE_VERSION;
                match write_ron_atomic(path, &to_save) {
                    Ok(()) => {
                        ctx.dirty_materials.remove(&selected_id);
                        self.status_message = Some(format!("Saved {}", path.display()));
                    }
                    Err(e) => self.status_message = Some(format!("Save failed: {e}")),
                }
            }
        });

        let (path, original_file) = materials.get(&selected_id)?;
        ui.small(format!("File: {}", path.display()));
        ui.separator();

        let mut edited = original_file.clone();
        let mut changed = false;
        let mut seal = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            // Live test-strip preview via CPU reference_glyphize + rasterize.
            if let Some(atlas) = atlas {
                self.ensure_preview_texture(ui.ctx(), &selected_id, &edited, atlas);
                if let Some(tex) = &self.preview_tex {
                    ui.label("Live Test Strip (0 -> 1 Luma + Diagonal Edge):");
                    ui.image((
                        tex.id(),
                        egui::vec2(tex.resolution()[0] as f32, tex.resolution()[1] as f32),
                    ));
                    ui.separator();
                }

                let asset = GlyphMaterialAsset {
                    file: edited.clone(),
                };
                let (_, warnings) = asset.resolve(atlas.table());
                if !warnings.is_empty() {
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 185, 80),
                        format!("{} character(s) missing from atlas", warnings.len()),
                    );
                }
            }

            ui.horizontal(|ui| {
                ui.label("Mode:");
                for (mode, label) in [
                    (GlyphMode::Ramp, "Ramp (A)"),
                    (GlyphMode::EdgeRamp, "EdgeRamp (B)"),
                    (GlyphMode::ShapeMatch, "ShapeMatch (C)"),
                ] {
                    if ui.selectable_value(&mut edited.mode, mode, label).changed() {
                        changed = true;
                        seal = true;
                    }
                }
            });
            if ui
                .checkbox(&mut edited.edge_overlay, "Edge Overlay (S1)")
                .changed()
            {
                changed = true;
                seal = true;
            }
            let r_glow = ui.add(egui::Slider::new(&mut edited.glow, 0.0..=1.0).text("Glow"));
            if r_glow.changed() {
                changed = true;
            }
            seal |= r_glow.drag_stopped() || r_glow.lost_focus();

            ui.separator();
            ui.label("Ramp (darkest -> brightest):");
            let r_ramp = ui.text_edit_singleline(&mut edited.ramp);
            if r_ramp.changed() {
                changed = true;
            }
            seal |= r_ramp.lost_focus();
            ui.horizontal(|ui| {
                if let Some(atlas) = atlas
                    && ui.button("Sort Ramp by Density").clicked()
                {
                    let mut chars: Vec<char> = edited.ramp.chars().collect();
                    chars.sort_by(|&a, &b| {
                        let da = atlas
                            .table()
                            .lookup(a)
                            .and_then(|e| atlas.descriptors.get(e.index as usize))
                            .map_or(0, |d| d.mean);
                        let db = atlas
                            .table()
                            .lookup(b)
                            .and_then(|e| atlas.descriptors.get(e.index as usize))
                            .map_or(0, |d| d.mean);
                        da.cmp(&db)
                    });
                    edited.ramp = chars.into_iter().collect();
                    changed = true;
                    seal = true;
                }
                if let Some(ch) = picked_char
                    && ui.button(format!("+ Append `{ch}` to Ramp")).clicked()
                {
                    edited.ramp.push(ch);
                    changed = true;
                    seal = true;
                }
            });

            ui.label("Edge Glyphs (| / - \\):");
            let r_edge = ui.text_edit_singleline(&mut edited.edge_glyphs);
            if r_edge.changed() {
                changed = true;
            }
            seal |= r_edge.lost_focus();

            let cand_count = edited.candidates.chars().count();
            ui.label(format!(
                "Mode C Candidates ({cand_count} / {MAX_CANDIDATES_DISPLAY}):"
            ));
            let r_cand = ui.text_edit_singleline(&mut edited.candidates);
            if r_cand.changed() {
                changed = true;
            }
            seal |= r_cand.lost_focus();
            if let Some(ch) = picked_char
                && cand_count < MAX_CANDIDATES_DISPLAY
                && ui
                    .button(format!("+ Append `{ch}` to Candidates"))
                    .clicked()
            {
                edited.candidates.push(ch);
                changed = true;
                seal = true;
            }

            ui.separator();
            ui.strong("Colour Rules");
            ui.horizontal(|ui| {
                ui.label("Foreground:");
                let mut is_flat = matches!(edited.color.fg, FgRule::Flat(_));
                if ui
                    .selectable_value(&mut is_flat, false, "FromScene")
                    .clicked()
                {
                    edited.color.fg = FgRule::default();
                    changed = true;
                    seal = true;
                }
                if ui.selectable_value(&mut is_flat, true, "Flat").clicked() {
                    edited.color.fg = FgRule::Flat(Rgba8::WHITE);
                    changed = true;
                    seal = true;
                }
            });
            match &mut edited.color.fg {
                FgRule::FromScene { boost, saturate } => {
                    let rb = ui.add(egui::Slider::new(boost, 0.1..=3.0).text("FG Boost"));
                    let rs = ui.add(egui::Slider::new(saturate, 0.0..=2.0).text("FG Saturate"));
                    if rb.changed() || rs.changed() {
                        changed = true;
                    }
                    seal |= rb.drag_stopped() || rs.drag_stopped();
                }
                FgRule::Flat(c) => {
                    let mut c32 = egui::Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a);
                    if ui.color_edit_button_srgba(&mut c32).changed() {
                        *c = Rgba8::new(c32.r(), c32.g(), c32.b(), c32.a());
                        changed = true;
                        seal = true;
                    }
                }
            }

            ui.horizontal(|ui| {
                ui.label("Background:");
                let mut kind = match edited.color.bg {
                    BgRule::Darken(_) => 0_u8,
                    BgRule::Flat(_) => 1_u8,
                    BgRule::Transparent => 2_u8,
                };
                if ui.selectable_value(&mut kind, 0, "Darken").clicked() {
                    edited.color.bg = BgRule::Darken(0.15);
                    changed = true;
                    seal = true;
                }
                if ui.selectable_value(&mut kind, 1, "Flat").clicked() {
                    edited.color.bg = BgRule::Flat(Rgba8::BLACK);
                    changed = true;
                    seal = true;
                }
                if ui.selectable_value(&mut kind, 2, "Transparent").clicked() {
                    edited.color.bg = BgRule::Transparent;
                    changed = true;
                    seal = true;
                }
            });
            match &mut edited.color.bg {
                BgRule::Darken(f) => {
                    let rd = ui.add(egui::Slider::new(f, 0.0..=1.0).text("BG Darken"));
                    if rd.changed() {
                        changed = true;
                    }
                    seal |= rd.drag_stopped();
                }
                BgRule::Flat(c) => {
                    let mut c32 = egui::Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a);
                    if ui.color_edit_button_srgba(&mut c32).changed() {
                        *c = Rgba8::new(c32.r(), c32.g(), c32.b(), c32.a());
                        changed = true;
                        seal = true;
                    }
                }
                BgRule::Transparent => {}
            }

            ui.separator();
            ui.strong("Shape Weights & Shimmer");
            for (val, range, label) in [
                (&mut edited.weights.mean, 0.0..=2.0, "Weight: Mean"),
                (&mut edited.weights.shape, 0.0..=2.0, "Weight: Shape"),
                (&mut edited.weights.edge, 0.0..=2.0, "Weight: Edge"),
                (
                    &mut edited.animation.shimmer_speed,
                    0.0..=10.0,
                    "Shimmer Speed",
                ),
                (
                    &mut edited.animation.shimmer_amplitude,
                    0.0..=0.5,
                    "Shimmer Amp",
                ),
                (&mut edited.animation.stability, 0.0..=1.0, "Stability"),
            ] {
                let r = ui.add(egui::Slider::new(val, range).text(label));
                if r.changed() {
                    changed = true;
                }
                seal |= r.drag_stopped() || r.lost_focus();
            }

            if let Some(msg) = &self.status_message {
                ui.separator();
                ui.label(msg);
            }
        });

        if changed {
            let cmd = EditMaterialCmd::new(
                selected_id,
                original_file.clone(),
                edited.clone(),
                commands.epoch(),
            );
            if let Err(err) = commands.execute(Box::new(cmd), ctx) {
                tracing::warn!(%err, "material edit failed");
            } else {
                updated_out = Some(edited);
            }
        }
        if seal {
            commands.seal_merge();
        }
        updated_out
    }

    #[allow(clippy::cast_precision_loss)]
    fn ensure_preview_texture(
        &mut self,
        egui_ctx: &egui::Context,
        id: &str,
        file: &GlyphMaterialFile,
        atlas: &AtlasAsset,
    ) {
        if self
            .last_preview_key
            .as_ref()
            .is_some_and(|(k, f)| k == id && f == file)
            && self.preview_tex.is_some()
        {
            return;
        }
        self.last_preview_key = Some((id.to_owned(), file.clone()));

        let cols = 24_u32;
        let rows = 3_u32;
        let cw = atlas.file.atlas.cell_px.x.max(1);
        let ch = atlas.file.atlas.cell_px.y.max(1);
        let width = cols * cw;
        let height = rows * ch;
        let total = (width * height) as usize;

        let mut lit = Vec::with_capacity(total);
        let mut depth = Vec::with_capacity(total);
        for py in 0..height {
            for px in 0..width {
                let u = (px as f32) / (width as f32);
                let v = (py as f32) / (height as f32);
                let l = (u * 0.95).clamp(0.02, 1.0);
                lit.push([l * 0.85, l * 0.95, l, 1.0]);
                // Diagonal depth step to exercise Mode B / Edge Overlay.
                depth.push(if u + v > 1.1 { 6.0 } else { 2.0 });
            }
        }
        let material = vec![0_u16; total];
        let asset = GlyphMaterialAsset { file: file.clone() };
        let (resolved, _) = asset.resolve(atlas.table());
        let fallback = atlas.table().lookup_or_fallback('?').map_or(0, |e| e.index);
        let inputs = GlyphizeInputs {
            width,
            height,
            cell_px: [cw, ch],
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &[resolved],
            placeholder_glyph: fallback,
            descriptors: &atlas.descriptors,
            prev_cells: None,
            prev_history: None,
        };
        let buf = reference_glyphize(&inputs, &GlyphizeSettings::default());
        let rgba = rasterize(&buf, atlas);
        let image = egui::ColorImage::from_rgba_unmultiplied(
            [width as usize, height as usize],
            rgba.pixels(),
        );
        self.preview_tex = Some(egui_ctx.load_texture(
            "gf_editor_mat_preview",
            image,
            egui::TextureOptions::NEAREST,
        ));
    }
}
