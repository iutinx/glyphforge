//! Single-cell diagnostic inspector panel (`docs/architecture.md` §13.5).

use gf_cellgrid::atlas::AtlasAsset;
use gf_cellgrid::desc::{COVERAGE_HEIGHT, COVERAGE_WIDTH};

use crate::viewport::CellInspectPayload;

/// Draws the Cell Inspector panel for the most recently clicked Scene View cell.
#[allow(clippy::cast_precision_loss)]
pub fn cell_inspector_ui(
    ui: &mut egui::Ui,
    payload: Option<&CellInspectPayload>,
    atlas: Option<&AtlasAsset>,
) {
    let Some(cell) = payload else {
        ui.label("Click any cell in the Scene View to inspect its statistics and winning glyph.");
        return;
    };

    let ch = atlas
        .and_then(|a| {
            a.table()
                .iter()
                .find_map(|(c, e)| (e.index == cell.glyph).then_some(c))
        })
        .unwrap_or('?');

    ui.horizontal(|ui| {
        ui.heading(format!("Cell ({}, {})", cell.cell_xy.x, cell.cell_xy.y));
        ui.separator();
        ui.strong(format!("`{ch}` (U+{:04X}, idx {})", ch as u32, cell.glyph));
        ui.separator();
        ui.monospace(format!(
            "FG #{:02X}{:02X}{:02X}  BG #{:02X}{:02X}{:02X}  Mat {}",
            cell.fg[0],
            cell.fg[1],
            cell.fg[2],
            cell.bg[0],
            cell.bg[1],
            cell.bg[2],
            cell.material_id
        ));
    });
    ui.colored_label(egui::Color32::from_rgb(130, 220, 255), &cell.reason);
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label("4x8 Block Luma");
                draw_4x8_grid(ui, &cell.grid_luma);
            });
            ui.add_space(16.0);
            if let Some(desc) = atlas.and_then(|a| a.descriptors.get(cell.glyph as usize)) {
                let cov_norm: [f32; 32] =
                    std::array::from_fn(|i| f32::from(desc.coverage[i]) / 255.0);
                ui.vertical(|ui| {
                    ui.label("4x8 Winning Glyph Coverage");
                    draw_4x8_grid(ui, &cov_norm);
                });
            }
            ui.add_space(16.0);
            ui.vertical(|ui| {
                ui.strong("Raw Block Stats");
                ui.monospace(format!("avg_luma:      {:.4}", cell.avg_luma));
                ui.monospace(format!("avg_depth:     {:.4}", cell.avg_depth));
                ui.monospace(format!("edge_strength: {:.4}", cell.edge_strength));
                ui.monospace(format!("flags:         0x{:08X}", cell.flags));
            });
        });

        if !cell.top_candidates.is_empty() {
            ui.add_space(8.0);
            ui.strong("Top Mode C Candidates (lower error wins)");
            egui::Grid::new("cell_insp_candidates")
                .striped(true)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("Glyph");
                    ui.strong("Idx");
                    ui.strong("Total");
                    ui.strong("Mean");
                    ui.strong("Shape");
                    ui.strong("Edge");
                    ui.end_row();

                    for &(idx, total, mean, shape, edge) in &cell.top_candidates {
                        let c = atlas
                            .and_then(|a| {
                                a.table()
                                    .iter()
                                    .find_map(|(ch, e)| (e.index == idx).then_some(ch))
                            })
                            .unwrap_or('?');
                        ui.monospace(format!("`{c}`"));
                        ui.monospace(format!("{idx}"));
                        ui.monospace(format!("{total:.4}"));
                        ui.monospace(format!("{mean:.4}"));
                        ui.monospace(format!("{shape:.4}"));
                        ui.monospace(format!("{edge:.4}"));
                        ui.end_row();
                    }
                });
        }
    });
}

#[allow(clippy::cast_precision_loss)]
fn draw_4x8_grid(ui: &mut egui::Ui, values: &[f32; 32]) {
    let cell_sz = 14.0_f32;
    let total_w = (COVERAGE_WIDTH as f32) * cell_sz;
    let total_h = (COVERAGE_HEIGHT as f32) * cell_sz;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(total_w, total_h), egui::Sense::hover());

    for gy in 0..COVERAGE_HEIGHT {
        for gx in 0..COVERAGE_WIDTH {
            let v = values[gy * COVERAGE_WIDTH + gx].clamp(0.0, 1.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let lum = (v * 255.0).round() as u8;
            let x = rect.min.x + (gx as f32) * cell_sz;
            let y = rect.min.y + (gy as f32) * cell_sz;
            let r = egui::Rect::from_min_size(
                egui::pos2(x, y),
                egui::vec2(cell_sz - 1.0, cell_sz - 1.0),
            );
            ui.painter()
                .rect_filled(r, 1.0, egui::Color32::from_gray(lum));
        }
    }
}
