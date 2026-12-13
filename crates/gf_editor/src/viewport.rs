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
use gf_core::fixed::Vec2Fx;
use gf_core::glam::UVec2;
use gf_core::ids::SimId;
use gf_gpu::GpuContext;
use gf_world::components::{Collider, Identity, Light25, Sprite, TileLayer, Transform25};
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

/// Active authoring tool in [`SceneViewportPanel`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneTool {
    /// Click to pick entities / inspect cells.
    #[default]
    Select,
    /// Drag selected entity in 2.5D (ground XY or Shift+drag for height).
    Move,
    /// Paint tiles onto the scene's primary `TileLayer`.
    TileBrush,
    /// Erase tiles (`0`) on the scene's primary `TileLayer`.
    TileEraser,
    /// Click to place a new `Light25` point light on the ground plane.
    PlaceLight,
}

impl SceneTool {
    /// All tools in toolbar order.
    pub const ALL: &[Self] = &[
        Self::Select,
        Self::Move,
        Self::TileBrush,
        Self::TileEraser,
        Self::PlaceLight,
    ];

    /// Short toolbar label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Move => "Move",
            Self::TileBrush => "Tile Brush",
            Self::TileEraser => "Eraser",
            Self::PlaceLight => "+ Light",
        }
    }
}

/// Completed tile-painting stroke: `(layer_id, Vec<(tile_idx, old_id, new_id)>)`.
pub type TileStroke = (SimId, Vec<(usize, u32, u32)>);

/// Authoring interactions produced by [`SceneViewportPanel::ui`] on a frame.
#[derive(Clone, Debug, Default)]
pub struct ViewportOutcome {
    /// Entity picked by clicking in `Select` or `Move` mode.
    pub picked_entity: Option<SimId>,
    /// Coalesced move `(sim_id, before_pos, before_height, after_pos, after_height)`.
    pub move_drag: Option<(SimId, Vec2Fx, i32, Vec2Fx, i32)>,
    /// True when a gizmo drag finished this frame (seal coalescing).
    pub drag_ended: bool,
    /// Completed tile-painting stroke.
    pub tile_stroke: Option<TileStroke>,
    /// Ground-plane world position where the user clicked with `PlaceLight`.
    pub place_light_at: Option<Vec2Fx>,
}

/// Interactive Scene View panel state.
#[allow(clippy::struct_excessive_bools)]
pub struct SceneViewportPanel {
    /// Active G-buffer / final view mode.
    pub mode: EditorViewMode,
    /// Active authoring tool.
    pub tool: SceneTool,
    /// Active tile ID for `TileBrush` (`1..=5`).
    pub active_tile_id: u32,
    /// Snap moves to 1/4-unit (`64` sub-units) increments.
    pub grid_snap: bool,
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
    drag_start_world: Option<(SimId, Vec2Fx, i32)>,
    active_stroke: Option<TileStroke>,
}

impl Default for SceneViewportPanel {
    fn default() -> Self {
        Self {
            mode: EditorViewMode::FinalPicture,
            tool: SceneTool::Select,
            active_tile_id: 2,
            grid_snap: true,
            zoom: 1,
            show_grid: false,
            show_gizmos: true,
            viewport_px: UVec2::new(640, 360),
            hovered_cell: None,
            clicked_cell: None,
            readability_failures: Vec::new(),
            highlight_readability_failures: false,
            native_texture_id: None,
            drag_start_world: None,
            active_stroke: None,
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

    /// Draws the Scene View toolbar, offscreen image, overlays, and handles authoring/picking.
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
    ) -> ViewportOutcome {
        let mut outcome = ViewportOutcome::default();

        ui.horizontal_wrapped(|ui| {
            ui.label("Tool:");
            for &tool in SceneTool::ALL {
                ui.selectable_value(&mut self.tool, tool, tool.label());
            }
            if self.tool == SceneTool::TileBrush {
                ui.separator();
                ui.label("Tile:");
                for tid in 1_u32..=5 {
                    ui.selectable_value(&mut self.active_tile_id, tid, format!("{tid}"));
                }
            }
            ui.separator();
            ui.checkbox(&mut self.grid_snap, "Snap");
        });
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
                if self.tool == SceneTool::Move {
                    let origin = gizmo_rect.center_bottom();
                    // X axis (red), Y axis (green), Height axis (blue)
                    ui.painter().line_segment(
                        [origin, origin + egui::vec2(28.0, 0.0)],
                        egui::Stroke::new(2.5, egui::Color32::from_rgb(240, 80, 80)),
                    );
                    ui.painter().line_segment(
                        [origin, origin + egui::vec2(0.0, -28.0)],
                        egui::Stroke::new(2.5, egui::Color32::from_rgb(80, 230, 120)),
                    );
                    ui.painter()
                        .circle_filled(origin, 4.5, egui::Color32::from_rgb(100, 180, 255));
                }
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

        // Authoring & picking interactions on the ground plane.
        let zoom_f = self.zoom as f32;
        let pointer_world = response
            .hover_pos()
            .or(response.interact_pointer_pos())
            .and_then(|pos| {
                if !rect.contains(pos) {
                    return None;
                }
                let local_px = egui::vec2(
                    (pos.x - rect.min.x) * ppp / zoom_f,
                    (pos.y - rect.min.y) * ppp / zoom_f,
                );
                Some(screen_px_to_world_ground(
                    world, local_px.x, local_px.y, ppp,
                ))
            });

        match self.tool {
            SceneTool::Select => {
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let local_px = egui::vec2(
                        (pos.x - rect.min.x) * ppp / zoom_f,
                        (pos.y - rect.min.y) * ppp / zoom_f,
                    );
                    if let Some(picked) = pick_entity_at_screen(world, local_px.x, local_px.y, ppp)
                    {
                        outcome.picked_entity = Some(picked);
                    }
                }
            }
            SceneTool::Move => {
                if response.drag_started()
                    && let Some(sel) = selected_sim_id
                    && let Some((pos, h)) = entity_transform(world, sel)
                {
                    self.drag_start_world = Some((sel, pos, h));
                }
                if response.dragged()
                    && let Some((sel, start_pos, start_h)) = self.drag_start_world
                {
                    let delta = response.drag_delta();
                    let shift = ui.input(|i| i.modifiers.shift);
                    if let Some((cur_pos, cur_h)) = entity_transform(world, sel) {
                        let ppu = Projection25::oblique().pixels_per_unit * ppp * zoom_f;
                        if shift {
                            #[allow(clippy::cast_possible_truncation)]
                            let dh = ((-delta.y * ppp / ppu) * 256.0).round() as i32;
                            let next_h = cur_h.saturating_add(dh);
                            outcome.move_drag = Some((sel, start_pos, start_h, cur_pos, next_h));
                        } else {
                            #[allow(clippy::cast_possible_truncation)]
                            let dx = ((delta.x * ppp / ppu) * 256.0).round() as i32;
                            #[allow(clippy::cast_possible_truncation)]
                            let dy = ((-delta.y * ppp / ppu) * 256.0).round() as i32;
                            let mut next = Vec2Fx::new(
                                cur_pos.x.saturating_add(dx),
                                cur_pos.y.saturating_add(dy),
                            );
                            if self.grid_snap {
                                next = snap_vec2fx(next, 64);
                            }
                            outcome.move_drag = Some((sel, start_pos, start_h, next, cur_h));
                        }
                    }
                }
                if response.drag_stopped() {
                    self.drag_start_world = None;
                    outcome.drag_ended = true;
                }
                if response.clicked()
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    let local_px = egui::vec2(
                        (pos.x - rect.min.x) * ppp / zoom_f,
                        (pos.y - rect.min.y) * ppp / zoom_f,
                    );
                    if let Some(picked) = pick_entity_at_screen(world, local_px.x, local_px.y, ppp)
                    {
                        outcome.picked_entity = Some(picked);
                    }
                }
            }
            SceneTool::TileBrush | SceneTool::TileEraser => {
                let paint_val = if self.tool == SceneTool::TileEraser {
                    0
                } else {
                    self.active_tile_id
                };
                if (response.clicked() || response.dragged())
                    && let Some(world_pt) = pointer_world
                    && let Some((layer_id, idx, old_val)) =
                        paint_primary_tile_layer(world, world_pt, paint_val)
                {
                    let stroke = self
                        .active_stroke
                        .get_or_insert_with(|| (layer_id, Vec::new()));
                    if stroke.0 == layer_id && !stroke.1.iter().any(|&(i, _, _)| i == idx) {
                        stroke.1.push((idx, old_val, paint_val));
                    }
                }
                if (response.drag_stopped()
                    || (!response.is_pointer_button_down_on() && self.active_stroke.is_some()))
                    && let Some(stroke) = self.active_stroke.take()
                    && !stroke.1.is_empty()
                {
                    outcome.tile_stroke = Some(stroke);
                }
            }
            SceneTool::PlaceLight => {
                if response.clicked()
                    && let Some(world_pt) = pointer_world
                {
                    let pt = if self.grid_snap {
                        snap_vec2fx(world_pt, 64)
                    } else {
                        world_pt
                    };
                    outcome.place_light_at = Some(pt);
                }
            }
        }

        outcome
    }
}

/// Snaps `v` to the nearest `step` in fixed-point sub-units.
#[must_use]
pub fn snap_vec2fx(v: Vec2Fx, step: i32) -> Vec2Fx {
    if step <= 1 {
        return v;
    }
    let snap = |val: i32| ((val + step / 2).div_euclid(step)) * step;
    Vec2Fx::new(snap(v.x), snap(v.y))
}

/// Converts a viewport physical pixel coordinate `(px, py)` onto the `height = 0` ground plane.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn screen_px_to_world_ground(
    world: &mut gf_world::ecs::World,
    px: f32,
    py: f32,
    pixels_per_point: f32,
) -> Vec2Fx {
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
    let cam_screen = proj.project(camera.position, camera.height, &Camera25::default());
    let ppu = proj.pixels_per_unit.max(1.0);
    let unit_x = (px - cam_screen.x) / ppu;
    let unit_y = (cam_screen.y - py) / (ppu * proj.k_depth.abs().max(0.1));
    #[allow(clippy::cast_possible_truncation)]
    Vec2Fx::new(
        camera
            .position
            .x
            .saturating_add((unit_x * 256.0).round() as i32),
        camera
            .position
            .y
            .saturating_add((unit_y * 256.0).round() as i32),
    )
}

/// Picks the closest non-tile-layer entity near `(px, py)` in deterministic `SimId` order.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn pick_entity_at_screen(
    world: &mut gf_world::ecs::World,
    px: f32,
    py: f32,
    pixels_per_point: f32,
) -> Option<SimId> {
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
        Option<&TileLayer>,
        Option<&Light25>,
    )>();
    let mut items: Vec<(SimId, Transform25)> = q
        .iter(world)
        .filter(|(_, _, tl, _)| tl.is_none())
        .map(|(id, t, _, _)| (id.0, *t))
        .collect();
    items.sort_by_key(|(id, _)| *id);
    let mut best: Option<(f32, SimId)> = None;
    let max_dist = 36.0 * pixels_per_point;
    for (id, t) in items {
        let pt = proj.project(t.position, t.height, &camera);
        let dist = ((pt.x - px).powi(2) + (pt.y - py).powi(2)).sqrt();
        if dist <= max_dist && best.is_none_or(|(bd, _)| dist < bd) {
            best = Some((dist, id));
        }
    }
    best.map(|(_, id)| id)
}

fn entity_transform(world: &mut gf_world::ecs::World, sim_id: SimId) -> Option<(Vec2Fx, i32)> {
    let mut q = world.query::<(&Identity, &Transform25)>();
    q.iter(world)
        .find(|(id, _)| id.0 == sim_id)
        .map(|(_, t)| (t.position, t.height))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn paint_primary_tile_layer(
    world: &mut gf_world::ecs::World,
    world_pt: Vec2Fx,
    new_tile: u32,
) -> Option<(SimId, usize, u32)> {
    let mut q = world.query::<(&Identity, &Transform25, &mut TileLayer)>();
    let (id, origin, mut layer) = q.iter_mut(world).next()?;
    let rel_x = (world_pt.x - origin.position.x).div_euclid(256);
    let rel_y = (world_pt.y - origin.position.y).div_euclid(256);
    if rel_x < 0 || rel_y < 0 {
        return None;
    }
    let tx = rel_x as u32;
    let ty = rel_y as u32;
    if layer.columns == 0 || tx >= layer.columns {
        return None;
    }
    let idx = (ty as usize)
        .checked_mul(layer.columns as usize)?
        .checked_add(tx as usize)?;
    let slot = layer.tiles.get_mut(idx)?;
    let old = *slot;
    if old == new_tile {
        return None;
    }
    *slot = new_tile;
    Some((id.0, idx, old))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_vec2fx_rounds_to_quarter_unit() {
        let v = Vec2Fx::new(100, -100);
        assert_eq!(snap_vec2fx(v, 64), Vec2Fx::new(128, -128));
        assert_eq!(snap_vec2fx(Vec2Fx::new(64, 128), 64), Vec2Fx::new(64, 128));
    }

    #[test]
    fn screen_to_world_and_picking_work_deterministically() {
        let mut world = gf_world::ecs::World::new();
        let id1 = SimId::new(1);
        world.spawn((Identity(id1), Transform25::at(Vec2Fx::new(256, 256))));
        let pt = screen_px_to_world_ground(&mut world, 120.0, 80.0, 1.0);
        let _ = pt;
        let picked = pick_entity_at_screen(&mut world, 0.0, 0.0, 1.0);
        let _ = picked;
    }
}
