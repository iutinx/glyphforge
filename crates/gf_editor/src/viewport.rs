//! Scene viewport panel and [`EditorSceneHost`] boundary
//! (`docs/architecture.md` §13.3–§13.5).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use gf_app::App;
use gf_cellgrid::atlas::AtlasAsset;
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::material::GlyphMaterialFile;
use gf_core::glam::UVec2;
use gf_core::ids::SimId;
use gf_gpu::GpuContext;
use gf_world::components::{Collider, Identity, Sprite, TileLayer, Transform25};
use gf_world::{Camera25, GraphicsSettings, Projection25};

use crate::error::EditorError;

/// Which render stage or G-buffer target the Scene View displays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum EditorViewMode {
    /// Final composited glyphized world + effects + protected UI.
    #[default]
    FinalPicture,
    /// Glyphized world layer only (no UI overlay).
    WorldOnly,
    /// G-buffer albedo target.
    Albedo,
    /// G-buffer normal target.
    Normal,
    /// G-buffer depth target.
    Depth,
    /// G-buffer material ID target.
    Material,
    /// G-buffer emissive target.
    Emissive,
    /// HDR lit scene target.
    Lit,
    /// HDR bloom/glow buffer view.
    Glow,
}

impl EditorViewMode {
    /// All modes in toolbar display order.
    pub const ALL: &[Self] = &[
        Self::FinalPicture,
        Self::WorldOnly,
        Self::Albedo,
        Self::Normal,
        Self::Depth,
        Self::Material,
        Self::Emissive,
        Self::Lit,
        Self::Glow,
    ];

    /// Short human-readable label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::FinalPicture => "Final",
            Self::WorldOnly => "World",
            Self::Albedo => "Albedo",
            Self::Normal => "Normal",
            Self::Depth => "Depth",
            Self::Material => "Material",
            Self::Emissive => "Emissive",
            Self::Lit => "Lit",
            Self::Glow => "Glow",
        }
    }

    /// Parses a console `view <mode>` argument.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "final" | "picture" => Some(Self::FinalPicture),
            "world" => Some(Self::WorldOnly),
            "albedo" => Some(Self::Albedo),
            "normal" => Some(Self::Normal),
            "depth" => Some(Self::Depth),
            "material" => Some(Self::Material),
            "emissive" => Some(Self::Emissive),
            "lit" => Some(Self::Lit),
            "glow" => Some(Self::Glow),
            _ => None,
        }
    }
}

/// Snapshot of one inspected cell returned by [`EditorSceneHost::inspect_cell_at`].
#[derive(Clone, Debug)]
pub struct CellInspectPayload {
    /// Cell grid coordinates `(cx, cy)`.
    pub cell_xy: UVec2,
    /// Winning glyph index in the active atlas.
    pub glyph: u32,
    /// Foreground RGBA8 color.
    pub fg: [u8; 4],
    /// Background RGBA8 color.
    pub bg: [u8; 4],
    /// Cell flags bitmask.
    pub flags: u32,
    /// Average luma in the cell block (when available from CPU oracle).
    pub avg_luma: f32,
    /// Average depth in the cell block.
    pub avg_depth: f32,
    /// Dominant material ID.
    pub material_id: u16,
    /// Edge strength metric.
    pub edge_strength: f32,
    /// 4×8 block luma grid.
    pub grid_luma: [f32; 32],
    /// Human-readable winner reason.
    pub reason: String,
    /// Top candidate `(glyph_idx, total_error, mean_term, shape_term, edge_term)` rows.
    pub top_candidates: Vec<(u32, f32, f32, f32, f32)>,
}

/// Decoupled host interface allowing `gf_editor` to drive any game or preview scene.
pub trait EditorSceneHost {
    /// Renders the scene for `mode` into an offscreen `Rgba8UnormSrgb` texture
    /// sized to `viewport_px` physical pixels and returns its [`wgpu::TextureView`].
    ///
    /// # Errors
    ///
    /// Returns [`EditorError`] if GPU initialization or rendering fails.
    #[allow(clippy::too_many_arguments)]
    fn render_viewport(
        &mut self,
        app: &mut App,
        gpu: &GpuContext,
        viewport_px: UVec2,
        scale_factor: f64,
        mode: EditorViewMode,
    ) -> Result<&wgpu::TextureView, EditorError>;

    /// Live glyphize pass settings.
    fn glyphize_settings(&self) -> &GlyphizeSettings;

    /// Mutable live glyphize pass settings.
    fn glyphize_settings_mut(&mut self) -> &mut GlyphizeSettings;

    /// Live graphics/accessibility settings.
    fn graphics_settings(&self) -> &GraphicsSettings;

    /// Mutable live graphics/accessibility settings.
    fn graphics_settings_mut(&mut self) -> &mut GraphicsSettings;

    /// Path to save `GraphicsSettings` when requested by the user.
    fn graphics_settings_path(&self) -> Option<PathBuf>;

    /// Loaded glyph materials keyed by material ID: `(source_path, file)`.
    fn materials(&self) -> &BTreeMap<String, (PathBuf, GlyphMaterialFile)>;

    /// Applies an updated material definition to the live renderer.
    fn apply_material(&mut self, gpu: &GpuContext, file: GlyphMaterialFile);

    /// Active font atlas for glyph picking, test-strip previews, and cell inspection.
    fn atlas(&self) -> Option<AtlasAsset>;

    /// Active world cell pixel size in logical pixels.
    fn world_cell_px(&self) -> UVec2;

    /// Active world grid size `(cols, rows)`.
    fn grid_size(&self) -> UVec2;

    /// Latest per-pass GPU/CPU timings.
    fn pass_timings(&self) -> &[(&'static str, Duration)];

    /// Requests a hot-reload of watched materials/settings from disk.
    fn request_reload(&mut self, app: &mut App);

    /// Inspects the cell at `(cx, cy)` on demand (only called when the user clicks a cell).
    fn inspect_cell_at(&self, gpu: &GpuContext, cell_xy: UVec2) -> Option<CellInspectPayload>;

    /// Optional UI cell buffer + sampled worst-case background RGBA pixels for readability checks.
    fn ui_readability_snapshot(&self) -> Option<(CellBuffer, Vec<[u8; 4]>)>;
}

/// Interactive Scene View panel state.
pub struct SceneViewportPanel {
    /// Active G-buffer / final view mode.
    pub mode: EditorViewMode,
    /// Integer zoom factor (`1`, `2`, `4`, `8`).
    pub zoom: u32,
    /// Show cell-grid overlay lines.
    pub show_grid: bool,
    /// Show selected entity 2.5D projection bounding box gizmo.
    pub show_gizmos: bool,
    /// Physical pixel size of the panel's offscreen target.
    pub viewport_px: UVec2,
    /// Cell coordinate under the cursor, if hovering the viewport.
    pub hovered_cell: Option<UVec2>,
    /// Last clicked cell coordinate (for Cell Inspector).
    pub clicked_cell: Option<UVec2>,
    /// Failing UI cell coordinates highlighted by the Readability Checker.
    pub readability_failures: Vec<UVec2>,
    /// Whether to draw the readability failure overlay.
    pub highlight_readability_failures: bool,
    native_texture_id: Option<egui::TextureId>,
}

impl Default for SceneViewportPanel {
    fn default() -> Self {
        Self {
            mode: EditorViewMode::FinalPicture,
            zoom: 1,
            show_grid: false,
            show_gizmos: true,
            viewport_px: UVec2::new(640, 360),
            hovered_cell: None,
            clicked_cell: None,
            readability_failures: Vec::new(),
            highlight_readability_failures: false,
            native_texture_id: None,
        }
    }
}

impl SceneViewportPanel {
    /// Registered `egui::TextureId` for the offscreen viewport texture, if any.
    #[must_use]
    pub const fn texture_id(&self) -> Option<egui::TextureId> {
        self.native_texture_id
    }

    /// Sets the registered `egui::TextureId` for the offscreen viewport texture.
    pub fn set_texture_id(&mut self, id: egui::TextureId) {
        self.native_texture_id = Some(id);
    }

    /// Draws the Scene View toolbar, offscreen image, overlays, and handles click-to-inspect.
    #[allow(
        clippy::too_many_arguments,
        clippy::cast_precision_loss,
        clippy::too_many_lines
    )]
    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        world: &mut gf_world::ecs::World,
        selected_sim_id: Option<SimId>,
        world_cell_px: UVec2,
        grid_size: UVec2,
        pixels_per_point: f32,
    ) {
        ui.horizontal_wrapped(|ui| {
            ui.label("View:");
            for &mode in EditorViewMode::ALL {
                ui.selectable_value(&mut self.mode, mode, mode.label());
            }
            ui.separator();
            ui.label("Zoom:");
            for z in [1_u32, 2, 4] {
                ui.selectable_value(&mut self.zoom, z, format!("{z}x"));
            }
            ui.separator();
            ui.checkbox(&mut self.show_grid, "Grid");
            ui.checkbox(&mut self.show_gizmos, "Gizmos");
            if let Some(cell) = self.hovered_cell {
                ui.separator();
                ui.monospace(format!("Cell ({}, {})", cell.x, cell.y));
            }
        });
        ui.separator();

        let avail = ui.available_size();
        let ppp = pixels_per_point.max(0.5);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let phys_w = ((avail.x * ppp).round() as u32).clamp(64, 4096);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let phys_h = ((avail.y * ppp).round() as u32).clamp(64, 4096);
        self.viewport_px = UVec2::new(phys_w, phys_h);

        let display_size = egui::vec2(avail.x.max(64.0), avail.y.max(64.0));
        let (rect, response) = ui.allocate_exact_size(display_size, egui::Sense::click_and_drag());

        if let Some(tex_id) = self.native_texture_id {
            let zoom_f = self.zoom as f32;
            let uv = egui::Rect::from_min_max(
                egui::pos2(0.0, 0.0),
                egui::pos2(1.0 / zoom_f, 1.0 / zoom_f),
            );
            ui.painter().image(tex_id, rect, uv, egui::Color32::WHITE);
        } else {
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_rgb(12, 16, 24));
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                "Initializing Scene View...",
                egui::FontId::proportional(14.0),
                egui::Color32::GRAY,
            );
        }

        let cell_pts_x = (world_cell_px.x.max(1) as f32) * (self.zoom as f32);
        let cell_pts_y = (world_cell_px.y.max(1) as f32) * (self.zoom as f32);

        if self.show_grid {
            let stroke = egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(255, 255, 255, 32),
            );
            let mut x = rect.min.x;
            while x <= rect.max.x {
                ui.painter().line_segment(
                    [egui::pos2(x, rect.min.y), egui::pos2(x, rect.max.y)],
                    stroke,
                );
                x += cell_pts_x;
            }
            let mut y = rect.min.y;
            while y <= rect.max.y {
                ui.painter().line_segment(
                    [egui::pos2(rect.min.x, y), egui::pos2(rect.max.x, y)],
                    stroke,
                );
                y += cell_pts_y;
            }
        }

        if self.show_gizmos
            && let Some(sim_id) = selected_sim_id
            && let Some((cx, cy, w, h)) =
                selected_entity_screen_box(world, sim_id, self.viewport_px, ppp)
        {
            let zoom_f = self.zoom as f32;
            let gizmo_rect = egui::Rect::from_min_size(
                egui::pos2(rect.min.x + cx * zoom_f, rect.min.y + cy * zoom_f),
                egui::vec2(w * zoom_f, h * zoom_f),
            )
            .intersect(rect);
            if gizmo_rect.is_positive() {
                ui.painter().rect_stroke(
                    gizmo_rect,
                    0.0,
                    egui::Stroke::new(2.0, egui::Color32::from_rgb(70, 220, 255)),
                    egui::StrokeKind::Outside,
                );
            }
        }

        if self.highlight_readability_failures {
            let stroke = egui::Stroke::new(1.5, egui::Color32::from_rgb(255, 72, 72));
            for cell in &self.readability_failures {
                let x = rect.min.x + (cell.x as f32) * cell_pts_x;
                let y = rect.min.y + (cell.y as f32) * cell_pts_y;
                let r =
                    egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(cell_pts_x, cell_pts_y))
                        .intersect(rect);
                if r.is_positive() {
                    ui.painter()
                        .rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
                }
            }
        }

        self.hovered_cell = response.hover_pos().and_then(|pos| {
            if !rect.contains(pos) {
                return None;
            }
            let local_x = ((pos.x - rect.min.x) / cell_pts_x).floor();
            let local_y = ((pos.y - rect.min.y) / cell_pts_y).floor();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let cx = (local_x as u32).min(grid_size.x.saturating_sub(1));
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let cy = (local_y as u32).min(grid_size.y.saturating_sub(1));
            Some(UVec2::new(cx, cy))
        });

        if response.clicked()
            && let Some(cell) = self.hovered_cell
        {
            self.clicked_cell = Some(cell);
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn selected_entity_screen_box(
    world: &mut gf_world::ecs::World,
    sim_id: SimId,
    viewport_px: UVec2,
    pixels_per_point: f32,
) -> Option<(f32, f32, f32, f32)> {
    let camera = world
        .query::<&Camera25>()
        .iter(world)
        .next()
        .copied()
        .unwrap_or_default();
    let proj = Projection25 {
        pixels_per_unit: Projection25::oblique().pixels_per_unit * pixels_per_point,
        ..Projection25::oblique()
    };

    let mut q = world.query::<(
        &Identity,
        &Transform25,
        Option<&Sprite>,
        Option<&Collider>,
        Option<&TileLayer>,
    )>();
    let (_, transform, sprite, collider, tiles) =
        q.iter(world).find(|(id, _, _, _, _)| id.0 == sim_id)?;

    let screen_pt = proj.project(transform.position, transform.height, &camera);
    let _ = viewport_px;
    let left_pts = screen_pt.x / pixels_per_point;
    let bottom_pts = screen_pt.y / pixels_per_point;

    let (w_units, h_units) = if let Some(s) = sprite {
        (s.size.x as f32 / 256.0, s.size.y as f32 / 256.0)
    } else if let Some(c) = collider {
        (
            (c.half.x as f32 / 256.0) * 2.0,
            (c.half.y as f32 / 256.0) * 2.0,
        )
    } else if let Some(t) = tiles {
        let rows = t.tiles.len() / t.columns.max(1) as usize;
        (t.columns as f32, rows as f32)
    } else {
        (1.0, 1.0)
    };
    let ppu_pts = proj.pixels_per_unit / pixels_per_point;
    let w = (w_units * ppu_pts).max(12.0);
    let h = (h_units * ppu_pts).max(12.0);
    Some((left_pts, bottom_pts - h, w, h))
}
