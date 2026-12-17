//! Docked `egui` + `winit` + `wgpu 31` editor application shell (`docs/architecture.md` §13.3–§13.4).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui_dock::{DockArea, Style, TabViewer};
use gf_app::{App, FrameStage};
use gf_cellgrid::color::Rgba8;
use gf_cellgrid::material::GlyphMaterialFile;
use gf_core::fixed::Vec2Fx;
use gf_core::glam::UVec2;
use gf_core::ids::SimId;
use gf_core::logging::LogBuffer;
use gf_core::time::Tick;
use gf_gpu::config::GpuConfig;
use gf_gpu::{AcquireOutcome, GpuContext, GpuSurface, PresentPolicy};
use gf_sim::hash::StateHash;
use gf_sim::input::SimInput;
use gf_sim::replay::Replay;
use gf_world::scene::{EntityBlueprint, SceneFile};
use gf_world::{
    Light25, LightKind, Transform25, WorldSnapshot, hash::state_hash as world_state_hash,
};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::{Window, WindowId};

use crate::command::{
    CommandStack, CreateEntityCmd, DeleteEntityCmd, EditorCommandCtx, InstantiatePrefabCmd,
    MoveEntityCmd, PaintTilesCmd, allocate_next_sim_id, capture_entity_blueprint,
    find_entity_by_sim_id,
};
use crate::console::{ConsoleActions, ConsolePanel};
use crate::error::EditorError;
use crate::panels::assets::AssetsBrowserPanel;
use crate::panels::cell_inspector::cell_inspector_ui;
use crate::panels::glyph_picker::GlyphPickerPanel;
use crate::panels::hierarchy::{HierarchyAction, HierarchyPanel};
use crate::panels::inspector::inspector_ui;
use crate::panels::material_editor::MaterialEditorPanel;
use crate::panels::prefab::{PrefabAction, PrefabPanel};
use crate::panels::project::ProjectPanel;
use crate::panels::readability::ReadabilityPanel;
use crate::panels::replay::ReplayPanel;
use crate::panels::tuner::GlyphizeTunerPanel;
use crate::profiler::ProfilerPanel;
use crate::renderer::EguiWgpuRenderer;
use crate::settings::{
    EditorSettingsFile, PanelTab, default_dock_state, load_editor_settings, save_editor_settings,
    write_ron_atomic,
};
use crate::viewport::{CellInspectPayload, EditorSceneHost, EditorViewMode, SceneViewportPanel};

/// Active Play-in-Editor session holding the pre-Play [`WorldSnapshot`] and recorded [`Replay`].
pub struct PlaySession {
    /// Snapshot captured when Play started, restored on Stop.
    pub snapshot: WorldSnapshot,
    /// Recorded simulation inputs during Play.
    pub replay: Replay,
    /// Periodic `(Tick, StateHash)` checkpoints.
    pub checkpoints: Vec<(Tick, StateHash)>,
}

/// Mutable state shared across all docked editor panels for one frame.
pub struct EditorState {
    /// Persistent user settings & dock layout.
    pub settings: EditorSettingsFile,
    /// Undo/redo command stack.
    pub commands: CommandStack,
    /// Scene viewport panel.
    pub viewport: SceneViewportPanel,
    /// Console panel.
    pub console: ConsolePanel,
    /// Profiler panel.
    pub profiler: ProfilerPanel,
    /// Entity hierarchy panel.
    pub hierarchy: HierarchyPanel,
    /// Glyphize & graphics tuner panel.
    pub tuner: GlyphizeTunerPanel,
    /// Font atlas glyph picker panel.
    pub glyph_picker: GlyphPickerPanel,
    /// Glyph material editor panel.
    pub material_editor: MaterialEditorPanel,
    /// WCAG UI readability checker panel.
    pub readability: ReadabilityPanel,
    /// Play-in-Editor replay & determinism scrubber panel.
    pub replay_panel: ReplayPanel,
    /// The project file, and the build of the project.
    pub project_panel: ProjectPanel,
    /// The files of the project, and the import of new ones.
    pub assets_panel: AssetsBrowserPanel,
    /// The prefabs of the project.
    pub prefab_panel: PrefabPanel,
    /// The directory of the project, which the panel builds.
    pub project_dir: PathBuf,
    /// Currently selected simulation entity ID in Hierarchy / Inspector.
    pub selected_entity: Option<SimId>,
    /// Whether the simulation is paused (Play/Pause transport).
    pub sim_paused: bool,
    /// One-shot flag to step a single sim tick while paused.
    pub step_one_tick: bool,
    /// Active Play-in-Editor session, if currently playing.
    pub play_session: Option<PlaySession>,
    /// Last inspected cell payload (from clicking in Scene View).
    pub inspected_cell: Option<CellInspectPayload>,
    /// Pending material save request (`None` = none, `Some(id)` = save specific, `""` = save all dirty).
    pub save_requested: Option<String>,
    /// Material IDs with unsaved edits.
    pub dirty_materials: BTreeSet<String>,
    /// Path used by `File -> Save Scene`.
    pub scene_save_path: PathBuf,
}

impl EditorState {
    /// Creates editor state initialized from persisted user settings and `log_buffer`.
    #[must_use]
    pub fn new(log_buffer: LogBuffer) -> Self {
        let settings = load_editor_settings();
        let mut viewport = SceneViewportPanel::default();
        viewport.mode = settings.view_mode;
        viewport.show_grid = settings.show_grid;
        Self {
            settings,
            commands: CommandStack::new(),
            viewport,
            console: ConsolePanel::new(log_buffer),
            profiler: ProfilerPanel::new(),
            hierarchy: HierarchyPanel::default(),
            tuner: GlyphizeTunerPanel::default(),
            glyph_picker: GlyphPickerPanel::default(),
            material_editor: MaterialEditorPanel::default(),
            readability: ReadabilityPanel::default(),
            replay_panel: ReplayPanel::default(),
            project_panel: ProjectPanel::default(),
            assets_panel: AssetsBrowserPanel::default(),
            prefab_panel: PrefabPanel::default(),
            project_dir: std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
            selected_entity: None,
            sim_paused: true,
            step_one_tick: false,
            play_session: None,
            inspected_cell: None,
            save_requested: None,
            dirty_materials: BTreeSet::new(),
            scene_save_path: PathBuf::from("edited_scene.scene.ron"),
        }
    }
}

/// Starts a Play-in-Editor session by capturing a [`WorldSnapshot`].
pub fn begin_play_in_editor(app: &mut App, state: &mut EditorState) {
    if state.play_session.is_some() {
        return;
    }
    let next_raw = {
        let mut q = app.world_mut().query::<&gf_world::components::Identity>();
        q.iter(app.world())
            .map(|id| id.0.as_u64())
            .max()
            .unwrap_or(0)
            .saturating_add(1)
    };
    let tick = app.clock().tick();
    let snapshot = WorldSnapshot::capture(app.world_mut(), tick, next_raw);
    let initial_hash = world_state_hash(app.world_mut());
    state.play_session = Some(PlaySession {
        snapshot,
        replay: Replay::new(1),
        checkpoints: vec![(tick, initial_hash)],
    });
    state.sim_paused = false;
}

/// Stops Play-in-Editor, restoring the pre-Play [`WorldSnapshot`] and storing the recorded replay.
pub fn stop_play_in_editor(app: &mut App, state: &mut EditorState) {
    let Some(session) = state.play_session.take() else {
        return;
    };
    let _ = session.snapshot.restore(app.world_mut());
    state.sim_paused = true;
    state.replay_panel.replay = Some(session.replay);
    state.replay_panel.checkpoints = session.checkpoints;
    state.replay_panel.scrub_index = 0;
}

/// Runs a complete editor UI + scene viewport pass into an offscreen target
/// (used by headless smoke tests and M7 acceptance tests).
///
/// # Errors
///
/// Returns [`EditorError`] if viewport rendering or `egui` rendering fails.
#[allow(clippy::too_many_arguments)]
pub fn run_headless_editor_frame(
    app: &mut App,
    host: &mut dyn EditorSceneHost,
    gpu: &GpuContext,
    egui_ctx: &egui::Context,
    renderer: &mut EguiWgpuRenderer,
    state: &mut EditorState,
    screen_px: UVec2,
    pixels_per_point: f32,
) -> Result<Vec<u8>, EditorError> {
    let vp_px = state.viewport.viewport_px;
    let scene_view = host.render_viewport(
        app,
        gpu,
        vp_px,
        f64::from(pixels_per_point),
        state.viewport.mode,
    )?;
    if let Some(id) = state.viewport.texture_id() {
        renderer.update_native_texture(id, gpu.device(), scene_view, wgpu::FilterMode::Nearest);
    } else {
        let id =
            renderer.register_native_texture(gpu.device(), scene_view, wgpu::FilterMode::Nearest);
        state.viewport.set_texture_id(id);
    }

    #[allow(clippy::cast_precision_loss)]
    let raw_input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(
                screen_px.x as f32 / pixels_per_point,
                screen_px.y as f32 / pixels_per_point,
            ),
        )),
        ..Default::default()
    };

    let mut output = egui_ctx.run_ui(raw_input, |ui| {
        draw_editor_ui(ui, app, host, gpu, state, pixels_per_point);
    });
    renderer.apply_textures_delta(gpu, &mut output.textures_delta);
    let primitives = egui_ctx.tessellate(output.shapes, output.pixels_per_point);

    let offscreen = gf_render::Offscreen::new_with_format(
        gpu.device(),
        screen_px,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("gf_editor headless frame"),
        });
    renderer.render(
        gpu,
        &mut encoder,
        offscreen.view(),
        wgpu::TextureFormat::Rgba8UnormSrgb,
        &primitives,
        screen_px,
        output.pixels_per_point,
        Some(wgpu::Color {
            r: 0.04,
            g: 0.05,
            b: 0.07,
            a: 1.0,
        }),
    )?;
    gpu.queue().submit([encoder.finish()]);
    Ok(offscreen.read(gpu)?)
}

struct EditorTabViewer<'a> {
    app: &'a mut App,
    host: &'a mut dyn EditorSceneHost,
    gpu: &'a GpuContext,
    state: &'a mut EditorState,
    console_actions: &'a mut ConsoleActions,
    pixels_per_point: f32,
}

impl TabViewer for EditorTabViewer<'_> {
    type Tab = PanelTab;

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::NULL.with(*tab)
    }

    #[allow(clippy::too_many_lines)]
    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match tab {
            PanelTab::SceneView => {
                let cell_px = self.host.world_cell_px();
                let grid_size = self.host.grid_size();
                let outcome = self.state.viewport.ui(
                    ui,
                    self.app.world_mut(),
                    self.state.selected_entity,
                    cell_px,
                    grid_size,
                    self.pixels_per_point,
                );
                if let Some(clicked) = self.state.viewport.clicked_cell.take() {
                    self.state.inspected_cell = self.host.inspect_cell_at(self.gpu, clicked);
                }
                if let Some(picked) = outcome.picked_entity {
                    self.state.selected_entity = Some(picked);
                }
                if let Some((sim_id, before_pos, before_height, after_pos, after_height)) =
                    outcome.move_drag
                {
                    let mut materials = copy_materials_map(self.host);
                    let mut glyphize = *self.host.glyphize_settings();
                    let mut graphics = self.host.graphics_settings().clone();
                    let mut ctx = EditorCommandCtx {
                        world: self.app.world_mut(),
                        glyphize_settings: &mut glyphize,
                        graphics_settings: &mut graphics,
                        materials: &mut materials,
                        dirty_materials: &mut self.state.dirty_materials,
                    };
                    let _ = self.state.commands.execute(
                        Box::new(MoveEntityCmd {
                            sim_id,
                            before_pos,
                            before_height,
                            after_pos,
                            after_height,
                            epoch: self.state.commands.epoch(),
                        }),
                        &mut ctx,
                    );
                }
                if outcome.drag_ended {
                    self.state.commands.seal_merge();
                }
                if let Some((layer_id, edits)) = outcome.tile_stroke {
                    let mut materials = copy_materials_map(self.host);
                    let mut glyphize = *self.host.glyphize_settings();
                    let mut graphics = self.host.graphics_settings().clone();
                    let mut ctx = EditorCommandCtx {
                        world: self.app.world_mut(),
                        glyphize_settings: &mut glyphize,
                        graphics_settings: &mut graphics,
                        materials: &mut materials,
                        dirty_materials: &mut self.state.dirty_materials,
                    };
                    let _ = self
                        .state
                        .commands
                        .execute(Box::new(PaintTilesCmd { layer_id, edits }), &mut ctx);
                }
                if let Some(pos) = outcome.place_light_at {
                    let new_id = allocate_next_sim_id(self.app.world_mut());
                    let mut materials = copy_materials_map(self.host);
                    let mut glyphize = *self.host.glyphize_settings();
                    let mut graphics = self.host.graphics_settings().clone();
                    let mut ctx = EditorCommandCtx {
                        world: self.app.world_mut(),
                        glyphize_settings: &mut glyphize,
                        graphics_settings: &mut graphics,
                        materials: &mut materials,
                        dirty_materials: &mut self.state.dirty_materials,
                    };
                    let _ = self.state.commands.execute(
                        Box::new(CreateEntityCmd {
                            cmd_label: "Place Light".to_owned(),
                            blueprint: EntityBlueprint {
                                name: Some(format!("light_{}", new_id.as_u64())),
                                sim_id: Some(new_id),
                                transform: Some(Transform25 {
                                    position: pos,
                                    height: 64,
                                }),
                                light: Some(Light25 {
                                    kind: LightKind::Point,
                                    radius: 1024,
                                    intensity: 220,
                                    colour: Rgba8::new(255, 196, 120, 255),
                                    ground_colour: None,
                                }),
                                ..EntityBlueprint::default()
                            },
                        }),
                        &mut ctx,
                    );
                    self.state.selected_entity = Some(new_id);
                }
            }
            PanelTab::Console => {
                let mut materials = copy_materials_map(self.host);
                let mut glyphize = *self.host.glyphize_settings();
                let mut graphics = self.host.graphics_settings().clone();
                let mut ctx = EditorCommandCtx {
                    world: self.app.world_mut(),
                    glyphize_settings: &mut glyphize,
                    graphics_settings: &mut graphics,
                    materials: &mut materials,
                    dirty_materials: &mut self.state.dirty_materials,
                };
                self.state
                    .console
                    .ui(ui, &mut ctx, &mut self.state.commands, self.console_actions);
                *self.host.glyphize_settings_mut() = glyphize;
                *self.host.graphics_settings_mut() = graphics;
            }
            PanelTab::Profiler => {
                self.state.profiler.ui(
                    ui,
                    self.gpu,
                    self.gpu.supports(wgpu::Features::TIMESTAMP_QUERY),
                );
            }
            PanelTab::Hierarchy => {
                if let Some(action) = self.state.hierarchy.ui(
                    ui,
                    self.app.world_mut(),
                    &mut self.state.selected_entity,
                ) {
                    let mut materials = copy_materials_map(self.host);
                    let mut glyphize = *self.host.glyphize_settings();
                    let mut graphics = self.host.graphics_settings().clone();
                    match action {
                        HierarchyAction::CreateEmpty => {
                            let new_id = allocate_next_sim_id(self.app.world_mut());
                            let mut ctx = EditorCommandCtx {
                                world: self.app.world_mut(),
                                glyphize_settings: &mut glyphize,
                                graphics_settings: &mut graphics,
                                materials: &mut materials,
                                dirty_materials: &mut self.state.dirty_materials,
                            };
                            if self
                                .state
                                .commands
                                .execute(
                                    Box::new(CreateEntityCmd {
                                        cmd_label: "Create Entity".to_owned(),
                                        blueprint: EntityBlueprint {
                                            name: Some(format!("entity_{}", new_id.as_u64())),
                                            sim_id: Some(new_id),
                                            transform: Some(Transform25::new()),
                                            ..EntityBlueprint::default()
                                        },
                                    }),
                                    &mut ctx,
                                )
                                .is_ok()
                            {
                                self.state.selected_entity = Some(new_id);
                            }
                        }
                        HierarchyAction::CreateLight => {
                            let new_id = allocate_next_sim_id(self.app.world_mut());
                            let mut ctx = EditorCommandCtx {
                                world: self.app.world_mut(),
                                glyphize_settings: &mut glyphize,
                                graphics_settings: &mut graphics,
                                materials: &mut materials,
                                dirty_materials: &mut self.state.dirty_materials,
                            };
                            if self
                                .state
                                .commands
                                .execute(
                                    Box::new(CreateEntityCmd {
                                        cmd_label: "Create Light".to_owned(),
                                        blueprint: EntityBlueprint {
                                            name: Some(format!("light_{}", new_id.as_u64())),
                                            sim_id: Some(new_id),
                                            transform: Some(Transform25 {
                                                position: Vec2Fx::ZERO,
                                                height: 64,
                                            }),
                                            light: Some(Light25 {
                                                kind: LightKind::Point,
                                                radius: 1024,
                                                intensity: 220,
                                                colour: Rgba8::new(255, 196, 120, 255),
                                                ground_colour: None,
                                            }),
                                            ..EntityBlueprint::default()
                                        },
                                    }),
                                    &mut ctx,
                                )
                                .is_ok()
                            {
                                self.state.selected_entity = Some(new_id);
                            }
                        }
                        HierarchyAction::Duplicate(src_id) => {
                            if let Some(entity) =
                                find_entity_by_sim_id(self.app.world_mut(), src_id)
                            {
                                let mut bp =
                                    capture_entity_blueprint(self.app.world(), entity, src_id);
                                let new_id = allocate_next_sim_id(self.app.world_mut());
                                bp.sim_id = Some(new_id);
                                bp.name = bp.name.map(|n| format!("{n}_copy"));
                                let mut ctx = EditorCommandCtx {
                                    world: self.app.world_mut(),
                                    glyphize_settings: &mut glyphize,
                                    graphics_settings: &mut graphics,
                                    materials: &mut materials,
                                    dirty_materials: &mut self.state.dirty_materials,
                                };
                                if self
                                    .state
                                    .commands
                                    .execute(
                                        Box::new(CreateEntityCmd {
                                            cmd_label: "Duplicate Entity".to_owned(),
                                            blueprint: bp,
                                        }),
                                        &mut ctx,
                                    )
                                    .is_ok()
                                {
                                    self.state.selected_entity = Some(new_id);
                                }
                            }
                        }
                        HierarchyAction::Delete(target_id) => {
                            let mut ctx = EditorCommandCtx {
                                world: self.app.world_mut(),
                                glyphize_settings: &mut glyphize,
                                graphics_settings: &mut graphics,
                                materials: &mut materials,
                                dirty_materials: &mut self.state.dirty_materials,
                            };
                            if self
                                .state
                                .commands
                                .execute(
                                    Box::new(DeleteEntityCmd {
                                        sim_id: target_id,
                                        captured: None,
                                    }),
                                    &mut ctx,
                                )
                                .is_ok()
                            {
                                self.state.selected_entity = None;
                            }
                        }
                    }
                }
            }
            PanelTab::Inspector => {
                let mut materials = copy_materials_map(self.host);
                let mut glyphize = *self.host.glyphize_settings();
                let mut graphics = self.host.graphics_settings().clone();
                let mut ctx = EditorCommandCtx {
                    world: self.app.world_mut(),
                    glyphize_settings: &mut glyphize,
                    graphics_settings: &mut graphics,
                    materials: &mut materials,
                    dirty_materials: &mut self.state.dirty_materials,
                };
                inspector_ui(
                    ui,
                    self.state.selected_entity,
                    &mut ctx,
                    &mut self.state.commands,
                );
            }
            PanelTab::GlyphizeTuner => {
                let mut materials = copy_materials_map(self.host);
                let mut glyphize = *self.host.glyphize_settings();
                let mut graphics = self.host.graphics_settings().clone();
                let gfx_path = self.host.graphics_settings_path();
                let mut ctx = EditorCommandCtx {
                    world: self.app.world_mut(),
                    glyphize_settings: &mut glyphize,
                    graphics_settings: &mut graphics,
                    materials: &mut materials,
                    dirty_materials: &mut self.state.dirty_materials,
                };
                self.state
                    .tuner
                    .ui(ui, &mut ctx, &mut self.state.commands, gfx_path.as_deref());
                *self.host.glyphize_settings_mut() = glyphize;
                *self.host.graphics_settings_mut() = graphics;
            }
            PanelTab::GlyphPicker => {
                let atlas = self.host.atlas();
                self.state.glyph_picker.ui(ui, atlas.as_ref());
            }
            PanelTab::MaterialEditor => {
                let atlas = self.host.atlas();
                let picked = self.state.glyph_picker.picked_char;
                let mut materials = copy_materials_map(self.host);
                let mut glyphize = *self.host.glyphize_settings();
                let mut graphics = self.host.graphics_settings().clone();
                let updated = {
                    let mut ctx = EditorCommandCtx {
                        world: self.app.world_mut(),
                        glyphize_settings: &mut glyphize,
                        graphics_settings: &mut graphics,
                        materials: &mut materials,
                        dirty_materials: &mut self.state.dirty_materials,
                    };
                    self.state.material_editor.ui(
                        ui,
                        self.host.materials(),
                        atlas.as_ref(),
                        picked,
                        &mut ctx,
                        &mut self.state.commands,
                    )
                };
                if let Some(file) = updated {
                    self.host.apply_material(self.gpu, file);
                }
            }
            PanelTab::CellInspector => {
                let atlas = self.host.atlas();
                cell_inspector_ui(ui, self.state.inspected_cell.as_ref(), atlas.as_ref());
            }
            PanelTab::Readability => {
                let snapshot = self.host.ui_readability_snapshot();
                self.state.readability.ui(
                    ui,
                    snapshot,
                    &mut self.state.viewport.highlight_readability_failures,
                    &mut self.state.viewport.readability_failures,
                );
            }
            PanelTab::Replay => {
                self.state.replay_panel.ui(ui);
            }
            PanelTab::Assets => {
                // A file dropped on the window is a file of the project
                // (docs/architecture.md 13.5): the import is the panel's.
                let dropped: Vec<PathBuf> = ui
                    .ctx()
                    .input(|input| input.raw.dropped_files.clone())
                    .into_iter()
                    .map(|file| file.path().to_path_buf())
                    .collect();
                self.state.assets_panel.ui(ui, &dropped);
            }
            PanelTab::Prefabs => {
                let selected = self.state.selected_entity;
                if let Some(action) = self
                    .state
                    .prefab_panel
                    .ui(ui, self.app.world_mut(), selected)
                    && let PrefabAction::Place { prefab, offset } = action
                {
                    let mut materials = copy_materials_map(self.host);
                    let mut glyphize = *self.host.glyphize_settings();
                    let mut graphics = self.host.graphics_settings().clone();
                    let mut ctx = EditorCommandCtx {
                        world: self.app.world_mut(),
                        glyphize_settings: &mut glyphize,
                        graphics_settings: &mut graphics,
                        materials: &mut materials,
                        dirty_materials: &mut self.state.dirty_materials,
                    };
                    let _ = self.state.commands.execute(
                        Box::new(InstantiatePrefabCmd {
                            cmd_label: format!("Place {}", prefab.name),
                            prefab,
                            offset: gf_core::fixed::Vec2Fx::new(offset.0, offset.1),
                            placed: None,
                        }),
                        &mut ctx,
                    );
                }
            }
            PanelTab::Project => {
                let directory = self.state.project_dir.clone();
                self.state
                    .project_panel
                    .ui(ui, &directory, env!("CARGO_PKG_VERSION"));
            }
        }
    }
}

fn copy_materials_map(host: &dyn EditorSceneHost) -> BTreeMap<String, GlyphMaterialFile> {
    host.materials()
        .iter()
        .map(|(k, (_, file))| (k.clone(), file.clone()))
        .collect()
}

#[allow(clippy::too_many_lines)]
fn draw_editor_ui(
    ui: &mut egui::Ui,
    app: &mut App,
    host: &mut dyn EditorSceneHost,
    gpu: &GpuContext,
    state: &mut EditorState,
    pixels_per_point: f32,
) {
    let mut console_actions = ConsoleActions::default();

    // Global keyboard shortcuts (Undo / Redo / Save).
    let (undo_key, redo_key) = ui.ctx().input(|i| {
        let mod_cmd = i.modifiers.command || i.modifiers.ctrl;
        let undo = mod_cmd && !i.modifiers.shift && i.key_pressed(egui::Key::Z);
        let redo = mod_cmd
            && ((i.modifiers.shift && i.key_pressed(egui::Key::Z)) || i.key_pressed(egui::Key::Y));
        (undo, redo)
    });

    if undo_key || redo_key {
        apply_undo_redo(app, host, gpu, state, undo_key);
    }

    egui::Panel::top("gf_editor_menu_bar").show(ui, |ui| {
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button("File", |ui| {
                if ui.button("Save Scene").clicked() {
                    let scene = SceneFile::from_world(app.world_mut(), "edited_scene");
                    let _ = write_ron_atomic(&state.scene_save_path, &scene);
                    ui.close();
                }
                if ui.button("Reload Assets").clicked() {
                    console_actions.reload_requested = true;
                    ui.close();
                }
                if ui.button("Save Editor Layout").clicked() {
                    state.settings.view_mode = state.viewport.mode;
                    state.settings.show_grid = state.viewport.show_grid;
                    save_editor_settings(&state.settings);
                    ui.close();
                }
            });
            ui.menu_button("Edit", |ui| {
                let undo_text = state
                    .commands
                    .undo_label()
                    .map_or_else(|| "Undo".to_owned(), |l| format!("Undo {l}"));
                if ui
                    .add_enabled(state.commands.can_undo(), egui::Button::new(undo_text))
                    .clicked()
                {
                    apply_undo_redo(app, host, gpu, state, true);
                    ui.close();
                }
                let redo_text = state
                    .commands
                    .redo_label()
                    .map_or_else(|| "Redo".to_owned(), |l| format!("Redo {l}"));
                if ui
                    .add_enabled(state.commands.can_redo(), egui::Button::new(redo_text))
                    .clicked()
                {
                    apply_undo_redo(app, host, gpu, state, false);
                    ui.close();
                }
            });
            ui.menu_button("View", |ui| {
                if ui.button("Reset Dock Layout").clicked() {
                    state.settings.dock_state = default_dock_state();
                    ui.close();
                }
            });

            ui.separator();
            if state.play_session.is_none() {
                if ui.button("▶ Play").clicked() {
                    begin_play_in_editor(app, state);
                }
            } else {
                let pause_label = if state.sim_paused {
                    "▶ Resume"
                } else {
                    "⏸ Pause"
                };
                if ui.button(pause_label).clicked() {
                    state.sim_paused = !state.sim_paused;
                }
                if ui
                    .add_enabled(state.sim_paused, egui::Button::new("⏭ Step"))
                    .clicked()
                {
                    state.step_one_tick = true;
                }
                if ui.button("⏹ Stop").clicked() {
                    stop_play_in_editor(app, state);
                }
            }
            ui.separator();
            ui.monospace(format!("Tick: {}", app.clock().tick()));
        });
    });

    let dock_style = Style::from_egui(ui.style().as_ref());
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ui, |ui| {
            let mut dock_state = std::mem::replace(
                &mut state.settings.dock_state,
                egui_dock::DockState::new(Vec::new()),
            );
            let mut viewer = EditorTabViewer {
                app,
                host,
                gpu,
                state,
                console_actions: &mut console_actions,
                pixels_per_point,
            };
            DockArea::new(&mut dock_state)
                .style(dock_style)
                .show_inside(ui, &mut viewer);
            state.settings.dock_state = dock_state;
        });

    if let Some(view_name) = console_actions.requested_view
        && let Some(mode) = EditorViewMode::from_name(&view_name)
    {
        state.viewport.mode = mode;
    }
    if console_actions.reload_requested {
        host.request_reload(app);
    }
}

fn apply_undo_redo(
    app: &mut App,
    host: &mut dyn EditorSceneHost,
    gpu: &GpuContext,
    state: &mut EditorState,
    is_undo: bool,
) {
    let mut materials = copy_materials_map(host);
    let before_materials = materials.clone();
    let mut glyphize = *host.glyphize_settings();
    let mut graphics = host.graphics_settings().clone();
    let mut ctx = EditorCommandCtx {
        world: app.world_mut(),
        glyphize_settings: &mut glyphize,
        graphics_settings: &mut graphics,
        materials: &mut materials,
        dirty_materials: &mut state.dirty_materials,
    };
    let result = if is_undo {
        state.commands.undo(&mut ctx)
    } else {
        state.commands.redo(&mut ctx)
    };
    if let Err(error) = result {
        tracing::error!(%error, "undo/redo failed");
    }
    *host.glyphize_settings_mut() = glyphize;
    *host.graphics_settings_mut() = graphics;
    for (id, mat) in materials {
        if before_materials.get(&id) != Some(&mat) {
            host.apply_material(gpu, mat);
        }
    }
}

/// Interactive windowed editor runner.
pub struct EditorApp {
    title: String,
    app: App,
    host: Box<dyn EditorSceneHost>,
    gpu_config: GpuConfig,
    state: EditorState,
    egui_ctx: egui::Context,
    window: Option<Arc<Window>>,
    egui_winit: Option<egui_winit::State>,
    gpu: Option<GpuContext>,
    surface: Option<GpuSurface<'static>>,
    egui_renderer: Option<EguiWgpuRenderer>,
    last_frame: Instant,
    should_exit: bool,
}

impl EditorApp {
    /// Creates a new windowed editor application around `app` and `host`.
    #[must_use]
    pub fn new(
        title: impl Into<String>,
        app: App,
        host: Box<dyn EditorSceneHost>,
        gpu_config: GpuConfig,
        log_buffer: LogBuffer,
    ) -> Self {
        Self {
            title: title.into(),
            app,
            host,
            gpu_config,
            state: EditorState::new(log_buffer),
            egui_ctx: egui::Context::default(),
            window: None,
            egui_winit: None,
            gpu: None,
            surface: None,
            egui_renderer: None,
            last_frame: Instant::now(),
            should_exit: false,
        }
    }

    /// Runs the `winit` event loop on the main thread until the window closes.
    ///
    /// # Errors
    ///
    /// Returns [`EditorError::Platform`] if the event loop cannot be created or run.
    pub fn run(mut self) -> Result<(), EditorError> {
        let event_loop = EventLoop::new()
            .map_err(|e| EditorError::Platform(format!("failed to create event loop: {e}")))?;
        event_loop
            .run_app(&mut self)
            .map_err(|e| EditorError::Platform(format!("event loop failed: {e}")))
    }

    #[allow(clippy::too_many_lines)]
    fn step_and_render(&mut self) {
        let now = Instant::now();
        let frame_dt = now.duration_since(self.last_frame);
        self.last_frame = now;

        let (Some(window), Some(gpu), Some(surface), Some(egui_winit), Some(egui_renderer)) = (
            self.window.as_ref(),
            self.gpu.as_ref(),
            self.surface.as_mut(),
            self.egui_winit.as_mut(),
            self.egui_renderer.as_mut(),
        ) else {
            return;
        };

        if !surface.is_active() {
            return;
        }
        match surface.acquire() {
            Ok(AcquireOutcome::Ready | AcquireOutcome::Suboptimal) => {}
            Ok(AcquireOutcome::Skipped(_)) => return,
            Err(error) => {
                tracing::error!(%error, "editor surface acquire failed");
                return;
            }
        }

        // Step asset hot-reload and optional simulation (recording PIE replay if active).
        self.app.run_stage(FrameStage::First);
        if !self.state.sim_paused {
            if let Some(session) = self.state.play_session.as_mut() {
                let tick = self.app.clock().tick();
                let actions = self.app.input().frame();
                session.replay.push(SimInput {
                    tick,
                    actions,
                    commands: Vec::new(),
                });
            }
            self.app.run_stage(FrameStage::SimDriver);
            if let Some(session) = self.state.play_session.as_mut() {
                let tick = self.app.clock().tick();
                if tick.as_u64().is_multiple_of(30) {
                    let h = world_state_hash(self.app.world_mut());
                    session.checkpoints.push((tick, h));
                }
            }
        } else if self.state.step_one_tick {
            self.state.step_one_tick = false;
            self.app.sim_tick();
        }
        self.app.run_stage(FrameStage::PreRender);
        self.app.run_stage(FrameStage::Extract);

        let scale_factor = window.scale_factor();
        let vp_px = self.state.viewport.viewport_px;
        match self.host.render_viewport(
            &mut self.app,
            gpu,
            vp_px,
            scale_factor,
            self.state.viewport.mode,
        ) {
            Ok(view) => {
                if let Some(id) = self.state.viewport.texture_id() {
                    egui_renderer.update_native_texture(
                        id,
                        gpu.device(),
                        view,
                        wgpu::FilterMode::Nearest,
                    );
                } else {
                    let id = egui_renderer.register_native_texture(
                        gpu.device(),
                        view,
                        wgpu::FilterMode::Nearest,
                    );
                    self.state.viewport.set_texture_id(id);
                }
            }
            Err(error) => tracing::error!(%error, "viewport render failed"),
        }

        let grid = self.host.grid_size();
        self.state
            .profiler
            .record_frame(frame_dt, self.host.pass_timings(), (grid.x, grid.y));

        let raw_input = egui_winit.take_egui_input(window);
        #[allow(clippy::cast_possible_truncation)]
        let ppp = scale_factor as f32;
        let mut output = self.egui_ctx.run_ui(raw_input, |ui| {
            draw_editor_ui(
                ui,
                &mut self.app,
                self.host.as_mut(),
                gpu,
                &mut self.state,
                ppp,
            );
        });
        egui_winit.handle_platform_output(window, output.platform_output);
        egui_renderer.apply_textures_delta(gpu, &mut output.textures_delta);
        let primitives = self
            .egui_ctx
            .tessellate(output.shapes, output.pixels_per_point);

        let Some(target_view) = surface.view() else {
            return;
        };
        let (surf_w, surf_h) = surface.size();
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("gf_editor frame"),
            });
        if let Err(error) = egui_renderer.render(
            gpu,
            &mut encoder,
            target_view,
            surface.format(),
            &primitives,
            UVec2::new(surf_w, surf_h),
            output.pixels_per_point,
            Some(wgpu::Color {
                r: 0.04,
                g: 0.05,
                b: 0.07,
                a: 1.0,
            }),
        ) {
            tracing::error!(%error, "egui render failed");
            return;
        }
        gpu.queue().submit([encoder.finish()]);
        surface.present();
        self.app.run_stage(FrameStage::Last);
    }
}

impl ApplicationHandler for EditorApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(LogicalSize::new(
                f64::from(self.state.settings.window_width),
                f64::from(self.state.settings.window_height),
            ));
        let Ok(window) = event_loop.create_window(attrs) else {
            tracing::error!("failed to create editor window");
            self.should_exit = true;
            event_loop.exit();
            return;
        };
        let window = Arc::new(window);
        let gpu = match GpuContext::new(&self.gpu_config) {
            Ok(gpu) => gpu,
            Err(error) => {
                tracing::error!(%error, "failed to create editor GPU context");
                self.should_exit = true;
                event_loop.exit();
                return;
            }
        };
        let mut surface = match GpuSurface::create(&gpu, Arc::clone(&window), PresentPolicy::Fifo) {
            Ok(surface) => surface,
            Err(error) => {
                tracing::error!(%error, "failed to create editor surface");
                self.should_exit = true;
                event_loop.exit();
                return;
            }
        };
        let size = window.inner_size();
        surface.resize(size.width, size.height);

        let egui_renderer = match EguiWgpuRenderer::new(&gpu) {
            Ok(r) => r,
            Err(error) => {
                tracing::error!(%error, "failed to create egui renderer");
                self.should_exit = true;
                event_loop.exit();
                return;
            }
        };

        let egui_winit = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            #[allow(clippy::cast_possible_truncation)]
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        self.window = Some(window);
        self.gpu = Some(gpu);
        self.surface = Some(surface);
        self.egui_renderer = Some(egui_renderer);
        self.egui_winit = Some(egui_winit);
        self.last_frame = Instant::now();
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if let (Some(window), Some(egui_winit)) = (self.window.as_ref(), self.egui_winit.as_mut()) {
            let response = egui_winit.on_window_event(window, &event);
            if response.repaint {
                window.request_redraw();
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                if let Some(window) = &self.window {
                    let logical = window.inner_size().to_logical::<f32>(window.scale_factor());
                    self.state.settings.window_width = logical.width.max(640.0);
                    self.state.settings.window_height = logical.height.max(480.0);
                    self.state.settings.view_mode = self.state.viewport.mode;
                    self.state.settings.show_grid = self.state.viewport.show_grid;
                    save_editor_settings(&self.state.settings);
                }
                self.should_exit = true;
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(surface) = self.surface.as_mut() {
                    surface.resize(size.width, size.height);
                }
            }
            WindowEvent::RedrawRequested => {
                self.step_and_render();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if !self.should_exit
            && let Some(window) = self.window.as_ref()
        {
            window.request_redraw();
        }
    }
}

/// Keeps [`Duration`] in scope for callers measuring editor frames.
pub type FrameDuration = Duration;

#[cfg(test)]
mod tests {
    use super::*;
    use gf_world::Transform25;

    #[test]
    fn pie_play_step_stop_restores_exact_state_hash() {
        let mut app = App::new();
        let entity = app.spawn(Transform25::at(Vec2Fx::new(256, 512)));
        let hash_before = world_state_hash(app.world_mut());

        let mut state = EditorState::new(LogBuffer::new());
        begin_play_in_editor(&mut app, &mut state);
        assert!(state.play_session.is_some());

        // Mutate the world during Play-in-Editor.
        if let Some(mut t) = app.world_mut().get_mut::<Transform25>(entity) {
            t.position = Vec2Fx::new(1024, 2048);
        }
        assert_ne!(world_state_hash(app.world_mut()), hash_before);

        stop_play_in_editor(&mut app, &mut state);
        assert!(state.play_session.is_none());
        assert!(state.replay_panel.replay.is_some());
        assert_eq!(world_state_hash(app.world_mut()), hash_before);
    }
}
