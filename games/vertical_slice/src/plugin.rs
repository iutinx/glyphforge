//! `gf_app::Plugin` and GPU `WorldPipeline` wiring for `vertical_slice`.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gf_app::{App, FrameStage, Plugin, SimStage};
use gf_assets::{AssetEvent, AssetServer, Handle};
use gf_audio::{AudioEngine, AudioEventQueue, synth_arpeggio_loop_wav, synth_tone_wav};
use gf_cellgrid::atlas::{AtlasAsset, AtlasLoader};
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::cell::CellFlags;
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::material::{GlyphMaterialAsset, GlyphMaterialLoader};
use gf_core::glam::{IVec2, UVec2};
use gf_gpu::config::{GpuBackend, GpuConfig};
use gf_gpu::surface::AcquireOutcome;
use gf_gpu::{GpuContext, GpuSurface, PresentPolicy};
use gf_input::{
    ActionMap, Actions, ActiveDevice, Bindings, BindingsLoader, PromptTable, PromptTableLoader,
};
use gf_platform::dirs::UserDirs;
use gf_platform::fs::UserDirKind;
use gf_render::{
    ExtractCtx, PipelineViewMode, RenderWorld, SheetAsset, SheetLoader, Sheets, TilesetAsset,
    TilesetLoader, Tilesets, UiOverlay, WorldPipeline, extract, present_policy_for,
};
use gf_ui::{StringTable, StringTableLoader, Theme, ThemeLoader, UiEvent, UiState};
use gf_world::components::TickInput;
use gf_world::ecs::{Query, Res, ResMut, Stored};
use gf_world::{
    Camera25, GraphicsSettings, GraphicsSettingsLoader, Name, Projection25, SceneFile, SceneLoader,
    Sprite, Transform25, spawn_scene,
};

use crate::sim::{BattleAction, SliceMode, SliceSim};
use crate::ui::build_ui_tree;

const WORLD_CELL: UVec2 = UVec2::new(6, 12);
const UI_CELL: UVec2 = UVec2::new(10, 20);

/// Plugin that runs the *Ruins Outpost* vertical slice inside `gf_app::App`.
pub struct VerticalSlicePlugin {
    pub(crate) gpu_config: GpuConfig,
    pub(crate) present: PresentPolicy,
    pub(crate) assets_pack: Option<PathBuf>,
    pub(crate) seed: u64,
}

/// ECS-stored deterministic simulation state and pending audio events.
pub(crate) struct SliceSimResource {
    pub(crate) sim: SliceSim,
    pub(crate) pending_audio: Vec<gf_audio::AudioEvent>,
}

type SyncEntityItem<'a> = (
    &'a Name,
    Option<&'a mut Transform25>,
    Option<&'a mut Sprite>,
    Option<&'a mut Camera25>,
);

#[allow(clippy::needless_pass_by_value)]
fn step_slice_sim(
    mut sim_res: ResMut<Stored<SliceSimResource>>,
    tick_input: Res<TickInput>,
    mut entities: Query<SyncEntityItem<'_>>,
) {
    let mut audio_queue = AudioEventQueue::new();
    let res = &mut sim_res.0;
    res.sim.step(&tick_input.0.actions, &mut audio_queue);
    res.pending_audio.extend(audio_queue.drain());

    let tick = res.sim.tick.as_u64();
    let walk_frame = u32::try_from((tick / 16) % 2).unwrap_or(0);
    let flame_frame = u32::try_from((tick / 12) % 2).unwrap_or(0);

    for (name, transform, sprite, camera) in &mut entities {
        match name.0.as_str() {
            "wanderer" => {
                if let Some(mut t) = transform {
                    t.position = res.sim.player_pos;
                }
                if let Some(mut s) = sprite {
                    s.frame = walk_frame;
                }
            }
            "archivist_npc" => {
                if let Some(mut s) = sprite {
                    s.frame = u32::try_from((tick / 40) % 2).unwrap_or(0);
                }
            }
            "shadow_golem" => {
                if let Some(mut t) = transform {
                    t.position = res.sim.enemy_pos;
                    t.height = if res.sim.enemy_defeated { -2048 } else { 0 };
                }
                if let Some(mut s) = sprite {
                    s.frame = u32::try_from((tick / 24) % 2).unwrap_or(0);
                }
            }
            "brazier_west" | "brazier_east" => {
                if let Some(mut s) = sprite {
                    s.frame = flame_frame;
                }
            }
            "camera" => {
                if let Some(mut c) = camera {
                    c.position = res.sim.player_pos;
                }
                if let Some(mut t) = transform {
                    t.position = res.sim.player_pos;
                }
            }
            _ => {}
        }
    }
}

impl VerticalSlicePlugin {
    /// Creates a new vertical slice plugin.
    #[must_use]
    pub fn new(
        gpu_config: GpuConfig,
        present: PresentPolicy,
        assets_pack: Option<PathBuf>,
        seed: u64,
    ) -> Self {
        Self {
            gpu_config,
            present,
            assets_pack,
            seed,
        }
    }

    /// Initializes assets, simulation, audio, and extract stages (shared by game and editor).
    pub(crate) fn build_shared(&self, app: &mut App) -> Rc<RefCell<SliceRuntime>> {
        let dev_roots = default_dev_roots();
        let candidates = AssetServer::default_archive_candidates(self.assets_pack.as_deref());
        let mut server = AssetServer::from_bundle_or_dirs(&candidates, &dev_roots);
        register_loaders(&mut server);
        app.set_assets(server);

        let mut rt = SliceRuntime::new(self.gpu_config.clone(), self.present, self.seed);
        let initial_sim = rt.load_all(app);
        rt.spawn_render_world(app);
        app.insert_resource(Stored(SliceSimResource {
            sim: initial_sim,
            pending_audio: Vec::new(),
        }));

        let rt = Rc::new(RefCell::new(rt));

        app.add_sim_system(SimStage::Update, step_slice_sim);

        let first_rt = Rc::clone(&rt);
        app.add_frame_system(FrameStage::First, move |app| {
            first_rt.borrow_mut().on_first(app);
        });

        let pre_rt = Rc::clone(&rt);
        app.add_frame_system(FrameStage::PreRender, move |app| {
            pre_rt.borrow_mut().on_pre_render(app);
        });

        let extract_rt = Rc::clone(&rt);
        app.add_frame_system(FrameStage::Extract, move |app| {
            extract_rt.borrow_mut().on_extract(app);
        });

        rt
    }

    /// Builds the game simulation/extract stages for hosting inside `gf_editor`.
    #[cfg(feature = "editor")]
    pub fn build_editor(&self, app: &mut App) -> crate::editor_host::VerticalSliceEditorHost {
        let rt = self.build_shared(app);
        crate::editor_host::VerticalSliceEditorHost::new(rt)
    }
}

impl Plugin for VerticalSlicePlugin {
    fn name(&self) -> &'static str {
        "vertical_slice"
    }

    fn build(&self, app: &mut App) {
        let rt = self.build_shared(app);
        let render_rt = Rc::clone(&rt);
        app.add_frame_system(FrameStage::Render, move |app| {
            render_rt.borrow_mut().on_render(app);
        });
    }
}

#[allow(clippy::struct_excessive_bools)]
pub(crate) struct SliceRuntime {
    seed: u64,
    audio_engine: AudioEngine,
    dirs: Option<UserDirs>,
    gpu_config: GpuConfig,
    present: PresentPolicy,
    gpu: Option<GpuState>,

    // Assets & handles
    world_atlas_handle: Option<Handle<AtlasAsset>>,
    pub(crate) world_atlas: Option<AtlasAsset>,
    pub(crate) world_atlas_dirty: bool,
    ui_atlas_handle: Option<Handle<AtlasAsset>>,
    pub(crate) ui_atlas: Option<AtlasAsset>,
    pub(crate) tilesets: Tilesets,
    pub(crate) tileset_id: gf_assets::AssetId,
    pub(crate) sheets: Sheets,
    pub(crate) sheets_dirty: bool,
    sheet_ids: SliceSheetIds,
    material_handles: Vec<Handle<GlyphMaterialAsset>>,
    pub(crate) materials: Vec<GlyphMaterialAsset>,
    pub(crate) materials_dirty: bool,
    bindings_handle: Option<Handle<Bindings>>,
    theme_neon: Theme,
    theme_high_contrast: Theme,
    strings: StringTable,
    prompts: PromptTable,

    // Rendering state
    pub(crate) projection: Projection25,
    pub(crate) glyphize: GlyphizeSettings,
    pub(crate) graphics: GraphicsSettings,
    pub(crate) view_mode: PipelineViewMode,
    pub(crate) render_world: Option<RenderWorld>,
    pub(crate) ui_state: UiState,
    pub(crate) ui_buffer: Option<CellBuffer>,
    pub(crate) ui_cell_px: UVec2,
    pub(crate) ui_origin_px: IVec2,
    last_mode: SliceMode,
    quit_requested: bool,
}

#[derive(Default)]
struct SliceSheetIds {
    wanderer: gf_assets::AssetId,
    archivist: gf_assets::AssetId,
    shadow_golem: gf_assets::AssetId,
    brazier: gf_assets::AssetId,
}

struct GpuState {
    context: GpuContext,
    surface: GpuSurface<'static>,
    pipeline: WorldPipeline,
}

impl SliceRuntime {
    fn new(gpu_config: GpuConfig, present: PresentPolicy, seed: u64) -> Self {
        let mut audio_engine = AudioEngine::new();
        register_synth_audio(&mut audio_engine);

        Self {
            seed,
            audio_engine,
            dirs: UserDirs::new("glyphforge_vertical_slice"),
            gpu_config,
            present,
            gpu: None,
            world_atlas_handle: None,
            world_atlas: None,
            world_atlas_dirty: false,
            ui_atlas_handle: None,
            ui_atlas: None,
            tilesets: Tilesets::new(),
            tileset_id: gf_assets::AssetId::default(),
            sheets: Sheets::new(),
            sheets_dirty: false,
            sheet_ids: SliceSheetIds::default(),
            material_handles: Vec::new(),
            materials: Vec::new(),
            materials_dirty: false,
            bindings_handle: None,
            theme_neon: Theme::default_builtin(),
            theme_high_contrast: Theme::high_contrast_builtin(),
            strings: StringTable::default(),
            prompts: PromptTable::default_builtin(),
            projection: Projection25::default(),
            glyphize: GlyphizeSettings::default(),
            graphics: GraphicsSettings::default(),
            view_mode: PipelineViewMode::FinalPicture,
            render_world: None,
            ui_state: UiState {
                active: true,
                ..UiState::default()
            },
            ui_buffer: None,
            ui_cell_px: UI_CELL,
            ui_origin_px: IVec2::ZERO,
            last_mode: SliceMode::Title,
            quit_requested: false,
        }
    }

    fn load_all(&mut self, app: &mut App) -> SliceSim {
        let loaded_bindings: Option<Bindings>;
        let scene;
        {
            let assets = app.assets_mut();

            // Atlases
            let world_h =
                assets.load::<AtlasAsset>(Path::new("fonts/bake/6x12/glyphs_regular.ron"));
            self.world_atlas = assets.get(&world_h).cloned();
            self.world_atlas_dirty = self.world_atlas.is_some();
            self.world_atlas_handle = Some(world_h);

            let ui_h = assets.load::<AtlasAsset>(Path::new("fonts/bake/10x20/glyphs_regular.ron"));
            self.ui_atlas = assets.get(&ui_h).cloned();
            self.ui_atlas_handle = Some(ui_h);

            // Bindings
            let bind_h = assets.load::<Bindings>(Path::new("bindings.ron"));
            loaded_bindings = assets.get(&bind_h).cloned();
            self.bindings_handle = Some(bind_h);

            // Themes & strings
            let neon_h = assets.load::<Theme>(Path::new("themes/neon.theme.ron"));
            if let Some(t) = assets.get(&neon_h) {
                self.theme_neon = t.clone();
            }
            let hc_h = assets.load::<Theme>(Path::new("themes/high_contrast.theme.ron"));
            if let Some(t) = assets.get(&hc_h) {
                self.theme_high_contrast = t.clone();
            }
            let str_h = assets.load::<StringTable>(Path::new("strings/en.strings.ron"));
            if let Some(s) = assets.get(&str_h) {
                self.strings = s.clone();
            }

            // Materials (order matches tileset & sprite material IDs 0..=7)
            let mat_paths = [
                "materials/default.glyphmat.ron",
                "materials/grass.glyphmat.ron",
                "materials/stone.glyphmat.ron",
                "materials/water.glyphmat.ron",
                "materials/rune_glow.glyphmat.ron",
                "materials/wall.glyphmat.ron",
                "materials/wanderer.glyphmat.ron",
                "materials/shadow_golem.glyphmat.ron",
            ];
            for path in mat_paths {
                let h = assets.load::<GlyphMaterialAsset>(Path::new(path));
                if let Some(m) = assets.get(&h).cloned() {
                    self.materials.push(m);
                }
                self.material_handles.push(h);
            }
            self.materials_dirty = !self.materials.is_empty();

            // Tileset
            let ts_h = assets.load::<TilesetAsset>(Path::new("tilesets/ruins_tileset.ron"));
            if let Some(ts) = assets.get(&ts_h).cloned() {
                self.tileset_id = ts_h.id();
                self.tilesets.insert(self.tileset_id, ts);
            }

            // Sprite sheets
            let w_h = assets.load::<SheetAsset>(Path::new("sprites/wanderer.ron"));
            if let Some(s) = assets.get(&w_h).cloned() {
                self.sheet_ids.wanderer = w_h.id();
                self.sheets.insert(w_h.id(), s);
            }
            let a_h = assets.load::<SheetAsset>(Path::new("sprites/archivist.ron"));
            if let Some(s) = assets.get(&a_h).cloned() {
                self.sheet_ids.archivist = a_h.id();
                self.sheets.insert(a_h.id(), s);
            }
            let g_h = assets.load::<SheetAsset>(Path::new("sprites/shadow_golem.ron"));
            if let Some(s) = assets.get(&g_h).cloned() {
                self.sheet_ids.shadow_golem = g_h.id();
                self.sheets.insert(g_h.id(), s);
            }
            let b_h = assets.load::<SheetAsset>(Path::new("sprites/brazier.ron"));
            if let Some(s) = assets.get(&b_h).cloned() {
                self.sheet_ids.brazier = b_h.id();
                self.sheets.insert(b_h.id(), s);
            }
            self.sheets_dirty = true;

            // Scene
            let scene_h = assets.load::<SceneFile>(Path::new("scenes/ruins_outpost.scene.ron"));
            scene = assets.get(&scene_h).cloned();
        }
        if let Some(bindings) = loaded_bindings {
            app.set_input(actions_from_bindings(bindings));
        }
        let sim = SliceSim::new(self.seed, scene.as_ref());
        self.ui_state.tree = build_ui_tree(&sim);
        self.last_mode = sim.mode;
        sim
    }

    fn spawn_render_world(&mut self, app: &mut App) {
        let scene_h = app
            .assets_mut()
            .load::<SceneFile>(Path::new("scenes/ruins_outpost.scene.ron"));
        let Some(mut scene) = app.assets().get(&scene_h).cloned() else {
            return;
        };
        for bp in &mut scene.entities {
            if let Some(tl) = &mut bp.tile_layer {
                tl.tileset = self.tileset_id;
            }
            if let Some(sp) = &mut bp.sprite {
                sp.sheet = match bp.name.as_deref() {
                    Some("wanderer") => self.sheet_ids.wanderer,
                    Some("archivist_npc") => self.sheet_ids.archivist,
                    Some("shadow_golem") => self.sheet_ids.shadow_golem,
                    Some("brazier_west" | "brazier_east") => self.sheet_ids.brazier,
                    _ => sp.sheet,
                };
            }
        }
        let mut alloc = gf_sim::ids::SimIdAllocator::new();
        let _ = spawn_scene(app.world_mut(), &scene, &mut alloc);
    }

    fn on_first(&mut self, app: &mut App) {
        app.assets_mut().poll();
        let events = app.assets_mut().drain_events();
        for ev in events {
            if let AssetEvent::Modified { path, .. } = ev {
                let s = path.to_string_lossy();
                if s.ends_with("glyphmat.ron") {
                    self.materials.clear();
                    for h in &self.material_handles {
                        if let Some(m) = app.assets().get(h).cloned() {
                            self.materials.push(m);
                        }
                    }
                    self.materials_dirty = true;
                } else if s.ends_with("bindings.ron")
                    && let Some(h) = &self.bindings_handle
                    && let Some(b) = app.assets().get(h).cloned()
                {
                    app.set_input(actions_from_bindings(b));
                }
            }
        }

        // Drain any audio queued during SimStage::Update.
        let (pending, player_pos) = {
            if let Some(mut sim_res) = app
                .world_mut()
                .get_resource_mut::<Stored<SliceSimResource>>()
            {
                let events = std::mem::take(&mut sim_res.0.pending_audio);
                (events, sim_res.0.sim.player_pos)
            } else {
                (Vec::new(), gf_core::fixed::Vec2Fx::ZERO)
            }
        };
        if !pending.is_empty() {
            self.audio_engine.process_events(&pending, player_pos);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn on_pre_render(&mut self, app: &mut App) {
        let scale = app.window_state().scale_factor.max(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let ui_cell = UVec2::new(
            (f64::from(UI_CELL.x) * scale).round() as u32,
            (f64::from(UI_CELL.y) * scale).round() as u32,
        )
        .max(UI_CELL);
        self.ui_cell_px = ui_cell;

        let ui_events = self
            .ui_state
            .tree
            .handle_input(app.input(), &[], UVec2::ZERO, ui_cell);

        let mut audio_q = AudioEventQueue::new();
        let (player_pos, tree_snapshot) = {
            let Some(mut sim_res) = app
                .world_mut()
                .get_resource_mut::<Stored<SliceSimResource>>()
            else {
                return;
            };
            let sim = &mut sim_res.0.sim;
            for ev in &ui_events {
                if let UiEvent::MenuSelected { tag, index, .. } = ev {
                    match (tag.as_deref(), *index) {
                        (Some("title_menu"), 0) => sim.mode = SliceMode::Explore,
                        (Some("title_menu"), 1) | (Some("pause_menu"), 3) => {
                            self.quit_requested = true;
                        }
                        (Some("battle_menu"), 0) => {
                            sim.apply_battle_action(BattleAction::Attack, &mut audio_q);
                        }
                        (Some("battle_menu"), 1) => {
                            sim.apply_battle_action(BattleAction::RunicStrike, &mut audio_q);
                        }
                        (Some("battle_menu"), 2) => {
                            sim.apply_battle_action(BattleAction::Potion, &mut audio_q);
                        }
                        (Some("battle_menu"), 3) => {
                            sim.apply_battle_action(BattleAction::Guard, &mut audio_q);
                        }
                        (Some("battle_menu"), _) => {
                            sim.apply_battle_action(BattleAction::Flee, &mut audio_q);
                        }
                        (Some("pause_menu"), 0) => sim.mode = sim.pre_pause_mode,
                        (Some("pause_menu"), 1) => {
                            if let Some(d) = &self.dirs
                                && let Some(save_dir) = d.dir(UserDirKind::Saves)
                                && let Ok(bytes) = sim.save_to_bytes()
                            {
                                let _ = std::fs::create_dir_all(&save_dir);
                                let _ = std::fs::write(save_dir.join("quicksave.gfsav"), bytes);
                            }
                            sim.mode = sim.pre_pause_mode;
                        }
                        (Some("pause_menu"), 2) => {
                            if let Some(d) = &self.dirs
                                && let Some(save_dir) = d.dir(UserDirKind::Saves)
                                && let Ok(bytes) = std::fs::read(save_dir.join("quicksave.gfsav"))
                            {
                                let _ = sim.load_from_bytes(&bytes);
                            }
                        }
                        _ => {}
                    }
                }
            }
            if sim.mode != self.last_mode {
                self.last_mode = sim.mode;
                (sim.player_pos, Some(build_ui_tree(sim)))
            } else if matches!(
                sim.mode,
                SliceMode::Explore | SliceMode::Dialog | SliceMode::Battle
            ) {
                (sim.player_pos, Some(build_ui_tree(sim)))
            } else {
                (sim.player_pos, None)
            }
        };
        if let Some(tree) = tree_snapshot {
            self.ui_state.tree = tree;
        }
        let drained = audio_q.drain();
        if !drained.is_empty() {
            self.audio_engine.process_events(&drained, player_pos);
        }

        // Build UI CellBuffer sized to the current window.
        let win_size = app.window_state().size;
        let cols_u32 = (win_size.0 / ui_cell.x).max(40);
        let rows_u32 = (win_size.1 / ui_cell.y).max(16);
        let cols = u16::try_from(cols_u32).unwrap_or(u16::MAX);
        let rows = u16::try_from(rows_u32).unwrap_or(u16::MAX);
        if let Some(atlas) = self.ui_atlas.as_ref().or(self.world_atlas.as_ref()) {
            let mut buf = CellBuffer::new(u32::from(cols), u32::from(rows));
            let theme = if self.graphics.high_contrast_ui {
                &self.theme_high_contrast
            } else {
                &self.theme_neon
            };
            let device = ActiveDevice::default();
            self.ui_state
                .tree
                .layout(cols, rows, &self.strings, Some((&self.prompts, device)));
            self.ui_state.tree.render(
                &mut buf,
                atlas.table(),
                theme,
                &self.strings,
                Some((&self.prompts, device)),
            );
            // Mark all non-empty UI cells as PROTECTED so glow/CRT never blurs text.
            for y in 0..buf.height() {
                for x in 0..buf.width() {
                    if let Some(c) = buf.get_mut(x, y)
                        && (c.glyph != 0 || c.bg != 0)
                    {
                        c.flags |= CellFlags::PROTECTED.bits();
                    }
                }
            }
            self.ui_buffer = Some(buf);
        }

        if self.quit_requested {
            app.fail_stage(FrameStage::PreRender, "quit requested");
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn on_extract(&mut self, app: &mut App) {
        let win_size = app.window_state().size;
        let scale = app.window_state().scale_factor.max(1.0);
        let mut proj = self.projection;
        proj.pixels_per_unit = (f64::from(proj.pixels_per_unit) * scale) as f32;
        let ctx = ExtractCtx {
            projection: proj,
            viewport_px: Some((win_size.0.max(1), win_size.1.max(1))),
            alpha: app.clock().alpha(),
        };
        self.render_world = Some(extract(app.world_mut(), &ctx));
    }

    fn on_render(&mut self, app: &mut App) {
        let Some(handle) = app.window_handle().cloned() else {
            return;
        };
        let win_size = app.window_state().size;
        if win_size.0 == 0 || win_size.1 == 0 {
            return;
        }

        if self.gpu.is_none() {
            let Ok(context) = GpuContext::new(&self.gpu_config) else {
                return;
            };
            let policy = if self.present == PresentPolicy::Immediate {
                PresentPolicy::Immediate
            } else {
                present_policy_for(self.graphics.vsync)
            };
            let Ok(surface) = GpuSurface::create(&context, handle, policy) else {
                return;
            };
            let Ok(pipeline) = WorldPipeline::new(&context) else {
                return;
            };
            self.gpu = Some(GpuState {
                context,
                surface,
                pipeline,
            });
        }

        let Some(gpu) = self.gpu.as_mut() else {
            return;
        };

        if self.world_atlas_dirty
            && let Some(atlas) = self.world_atlas.as_ref()
        {
            gpu.pipeline.set_atlas(&gpu.context, atlas);
            self.world_atlas_dirty = false;
        }
        if self.materials_dirty
            && let Some(atlas) = self.world_atlas.as_ref()
        {
            gpu.pipeline
                .set_materials(&gpu.context, atlas, &self.materials);
            self.materials_dirty = false;
        }
        if self.sheets_dirty {
            gpu.pipeline.set_sheets(&gpu.context, &self.sheets);
            self.sheets_dirty = false;
        }

        if gpu.surface.size() != win_size {
            gpu.surface.resize(win_size.0, win_size.1);
        }

        let Some(render_world) = self.render_world.as_ref() else {
            return;
        };

        let scale = app.window_state().scale_factor.max(1.0);
        let world_cell_px = if scale >= 1.5 {
            WORLD_CELL * 2
        } else {
            WORLD_CELL
        };

        match gpu.surface.acquire() {
            Ok(AcquireOutcome::Ready | AcquireOutcome::Suboptimal) => {}
            Ok(AcquireOutcome::Skipped(_)) => return,
            Err(error) => {
                tracing::warn!(%error, "surface acquire failed");
                return;
            }
        }

        let Some(target_view) = gpu.surface.view() else {
            return;
        };

        let ui_overlay = self.ui_buffer.as_ref().map(|buf| UiOverlay {
            buffer: buf,
            cell_px: self.ui_cell_px,
            origin_px: self.ui_origin_px,
            atlas: self.ui_atlas.as_ref(),
        });

        let target_format = gpu.surface.format();
        let (tw, th) = gpu.surface.size();
        if let Err(error) = gpu.pipeline.render_to_view(
            &gpu.context,
            target_view,
            target_format,
            UVec2::new(tw, th),
            world_cell_px,
            render_world,
            &mut self.tilesets,
            &mut self.sheets,
            &mut self.glyphize,
            &self.graphics,
            self.view_mode,
            ui_overlay,
        ) {
            tracing::error!(%error, "vertical_slice render failed");
        }
        gpu.surface.present();
    }
}

fn default_dev_roots() -> Vec<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let slice_assets = manifest.join("assets");
    let shared_assets = manifest.join("../../assets");
    vec![
        slice_assets,
        shared_assets,
        PathBuf::from("games/vertical_slice/assets"),
        PathBuf::from("assets"),
    ]
}

fn register_loaders(server: &mut AssetServer) {
    server.add_loader(Box::new(AtlasLoader));
    server.add_loader(Box::new(BindingsLoader));
    server.add_loader(Box::new(TilesetLoader));
    server.add_loader(Box::new(SheetLoader));
    server.add_loader(Box::new(GlyphMaterialLoader));
    server.add_loader(Box::new(ThemeLoader));
    server.add_loader(Box::new(StringTableLoader));
    server.add_loader(Box::new(PromptTableLoader));
    server.add_loader(Box::new(SceneLoader));
    server.add_loader(Box::new(GraphicsSettingsLoader));
}

fn actions_from_bindings(bindings: Bindings) -> Actions {
    let mut map = ActionMap::new();
    for action in &bindings.actions {
        map.add(action.clone());
    }
    let mut actions = Actions::new(map);
    for ctx in bindings.contexts {
        actions.push_context(ctx);
    }
    actions
}

fn register_synth_audio(engine: &mut AudioEngine) {
    let clips: [(&str, Vec<u8>); 8] = [
        (
            "explore_theme",
            synth_arpeggio_loop_wav(&[220.0, 261.63, 329.63, 392.0, 329.63, 261.63], 0.45, 0.22),
        ),
        (
            "battle_theme",
            synth_arpeggio_loop_wav(&[293.66, 349.23, 440.0, 523.25, 440.0, 349.23], 0.24, 0.28),
        ),
        ("ui_confirm", synth_tone_wav(520.0, 780.0, 0.09, 0.3)),
        ("ui_open", synth_tone_wav(360.0, 540.0, 0.08, 0.25)),
        ("heal", synth_tone_wav(440.0, 880.0, 0.22, 0.3)),
        ("step", synth_tone_wav(140.0, 90.0, 0.05, 0.18)),
        ("hit", synth_tone_wav(220.0, 75.0, 0.14, 0.35)),
        ("rune", synth_tone_wav(480.0, 960.0, 0.18, 0.32)),
    ];
    for (key, bytes) in clips {
        if let Err(error) = engine.register_clip_bytes(key, bytes) {
            tracing::warn!(clip = key, %error, "failed to register synth audio clip");
        }
    }
}

/// Converts platform backend preference to `gf_gpu::config::GpuBackend`.
#[must_use]
pub const fn gpu_backend_from_platform(pref: gf_platform::config::BackendPreference) -> GpuBackend {
    match pref {
        gf_platform::config::BackendPreference::Auto => GpuBackend::Auto,
        gf_platform::config::BackendPreference::Metal => GpuBackend::Metal,
        gf_platform::config::BackendPreference::Dx12 => GpuBackend::Dx12,
        gf_platform::config::BackendPreference::Vulkan => GpuBackend::Vulkan,
    }
}
