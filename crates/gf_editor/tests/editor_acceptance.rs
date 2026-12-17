//! Milestone 7 acceptance tests:
//! 1. Look tuning + drag-coalesced undo/redo + atomic LF-only RON save-back.
//! 2. Reflected component editing + undo restoring exact `gf_world::state_hash`.
//! 3. Headless GPU editor frame rendering and viewport resize with zero validation errors.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use gf_app::App;
use gf_assets::{AssetServer, read_versioned};
use gf_cellgrid::atlas::AtlasAsset;
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::color::Rgba8;
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::material::{
    GlyphMaterialAsset, GlyphMaterialFile, GlyphMaterialLoader, GlyphMode,
};
use gf_core::fixed::Vec2Fx;
use gf_core::glam::UVec2;
use gf_core::logging::LogBuffer;
use gf_editor::{
    CellInspectPayload, CommandStack, EditMaterialCmd, EditorCommandCtx, EditorError,
    EditorSceneHost, EditorState, EditorViewMode, EguiWgpuRenderer, SetComponentFieldCmd,
    SetGlyphizeSettingsCmd, run_headless_editor_frame, write_ron_atomic,
};
use gf_gpu::GpuContext;
use gf_gpu::config::GpuConfig;
use gf_reflect::ReflectValue;
use gf_render::Offscreen;
use gf_world::components::{Identity, Light25, LightKind, Sprite, Transform25};
use gf_world::{GraphicsSettings, TypeRegistry, state_hash};

#[test]
fn look_tune_undo_redo_and_atomic_ron_save_round_trip() {
    let src_path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets/materials/stone.glyphmat.ron");
    let mut server = AssetServer::new();
    server.add_loader(Box::new(GlyphMaterialLoader));
    let h = server.load::<GlyphMaterialAsset>(&src_path);
    let original = server.get(&h).expect("load stone").file.clone();

    let mut world = gf_world::ecs::World::new();
    world.insert_resource(TypeRegistry::with_core_components());
    let mut glyphize = GlyphizeSettings::default();
    let mut graphics = GraphicsSettings::default();
    let mut materials = BTreeMap::from([(original.id.clone(), original.clone())]);
    let mut dirty = BTreeSet::new();
    let mut stack = CommandStack::new();

    {
        let mut ctx = EditorCommandCtx {
            world: &mut world,
            glyphize_settings: &mut glyphize,
            graphics_settings: &mut graphics,
            materials: &mut materials,
            dirty_materials: &mut dirty,
        };

        // Coalesce 10 slider drag updates into 1 undo entry.
        for step in 1_u8..=10 {
            let mut next_g = *ctx.glyphize_settings;
            next_g.hysteresis = 0.15 + f32::from(step) * 0.01;
            stack
                .execute(
                    Box::new(SetGlyphizeSettingsCmd {
                        before: *ctx.glyphize_settings,
                        after: next_g,
                        epoch: stack.epoch(),
                    }),
                    &mut ctx,
                )
                .expect("glyphize cmd");
        }
        assert_eq!(stack.undo_len(), 1);
        stack.seal_merge();

        let mut edited_mat = original.clone();
        edited_mat.mode = GlyphMode::ShapeMatch;
        edited_mat.glow = 0.75;
        stack
            .execute(
                Box::new(EditMaterialCmd::new(
                    original.id.clone(),
                    original.clone(),
                    edited_mat.clone(),
                    stack.epoch(),
                )),
                &mut ctx,
            )
            .expect("material cmd");
        assert_eq!(stack.undo_len(), 2);
        assert!(ctx.dirty_materials.contains(&original.id));

        // Undo & redo material edit.
        stack.undo(&mut ctx).expect("undo mat");
        assert_eq!(ctx.materials[&original.id], original);
        stack.redo(&mut ctx).expect("redo mat");
        assert_eq!(ctx.materials[&original.id], edited_mat);
    }

    let tmp_dir = std::env::temp_dir().join("gf_editor_acceptance_save");
    let dst_path = tmp_dir.join("stone.glyphmat.ron");
    write_ron_atomic(&dst_path, &materials[&original.id]).expect("atomic save");

    let saved_bytes = std::fs::read(&dst_path).expect("read saved");
    assert!(!saved_bytes.contains(&b'\r'), "must use LF line endings");
    let reloaded: GlyphMaterialFile =
        read_versioned(&saved_bytes, &dst_path, &[], true, &[]).expect("strict reload");
    assert_eq!(reloaded.mode, GlyphMode::ShapeMatch);
    assert!((reloaded.glow - 0.75).abs() < 1e-6);

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn reflected_component_edit_and_undo_restores_state_hash() {
    let mut app = App::new();
    let entity = app.spawn((
        Transform25::at(Vec2Fx::new(256, 512)),
        Light25 {
            kind: LightKind::Point,
            radius: 1024,
            intensity: 180,
            colour: Rgba8::WHITE,
            ground_colour: None,
        },
        Sprite {
            sheet: gf_core::ids::AssetId::nil(),
            frame: 0,
            size: Vec2Fx::new(256, 256),
        },
    ));
    let sim_id = app.world().get::<Identity>(entity).expect("identity").0;
    let initial_hash = state_hash(app.world_mut());

    let mut glyphize = GlyphizeSettings::default();
    let mut graphics = GraphicsSettings::default();
    let mut materials = BTreeMap::new();
    let mut dirty = BTreeSet::new();
    let mut stack = CommandStack::new();

    {
        let mut ctx = EditorCommandCtx {
            world: app.world_mut(),
            glyphize_settings: &mut glyphize,
            graphics_settings: &mut graphics,
            materials: &mut materials,
            dirty_materials: &mut dirty,
        };

        stack
            .execute(
                Box::new(SetComponentFieldCmd::new(
                    sim_id,
                    "Transform25",
                    "position",
                    ReflectValue::Vec2Fx(Vec2Fx::new(256, 512)),
                    ReflectValue::Vec2Fx(Vec2Fx::new(1024, 768)),
                    stack.epoch(),
                )),
                &mut ctx,
            )
            .expect("edit position");
        stack.seal_merge();

        stack
            .execute(
                Box::new(SetComponentFieldCmd::new(
                    sim_id,
                    "Light25",
                    "intensity",
                    ReflectValue::U8(180),
                    ReflectValue::U8(64),
                    stack.epoch(),
                )),
                &mut ctx,
            )
            .expect("edit light");
    }

    assert_ne!(state_hash(app.world_mut()), initial_hash);

    {
        let mut ctx = EditorCommandCtx {
            world: app.world_mut(),
            glyphize_settings: &mut glyphize,
            graphics_settings: &mut graphics,
            materials: &mut materials,
            dirty_materials: &mut dirty,
        };
        stack.undo(&mut ctx).expect("undo light");
        stack.undo(&mut ctx).expect("undo position");
    }

    assert_eq!(state_hash(app.world_mut()), initial_hash);
}

struct StubHost {
    glyphize: GlyphizeSettings,
    graphics: GraphicsSettings,
    materials: BTreeMap<String, (PathBuf, GlyphMaterialFile)>,
    offscreen: Option<Offscreen>,
}

impl EditorSceneHost for StubHost {
    fn render_viewport(
        &mut self,
        _app: &mut App,
        gpu: &GpuContext,
        viewport_px: UVec2,
        _scale_factor: f64,
        _mode: EditorViewMode,
    ) -> Result<&wgpu::TextureView, EditorError> {
        let size = UVec2::new(viewport_px.x.max(64), viewport_px.y.max(64));
        if self.offscreen.as_ref().is_none_or(|o| o.size() != size) {
            self.offscreen = Some(Offscreen::new_sampled(
                gpu.device(),
                size,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            ));
        }
        let view = self.offscreen.as_ref().expect("offscreen").view();
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("stub host clear"),
            });
        {
            let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("stub clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.1,
                            g: 0.7,
                            b: 0.3,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        gpu.queue().submit([encoder.finish()]);
        Ok(view)
    }

    fn glyphize_settings(&self) -> &GlyphizeSettings {
        &self.glyphize
    }
    fn glyphize_settings_mut(&mut self) -> &mut GlyphizeSettings {
        &mut self.glyphize
    }
    fn graphics_settings(&self) -> &GraphicsSettings {
        &self.graphics
    }
    fn graphics_settings_mut(&mut self) -> &mut GraphicsSettings {
        &mut self.graphics
    }
    fn graphics_settings_path(&self) -> Option<PathBuf> {
        None
    }
    fn materials(&self) -> &BTreeMap<String, (PathBuf, GlyphMaterialFile)> {
        &self.materials
    }
    fn apply_material(&mut self, _gpu: &GpuContext, _file: GlyphMaterialFile) {}
    fn atlas(&self) -> Option<AtlasAsset> {
        None
    }
    fn world_cell_px(&self) -> UVec2 {
        UVec2::new(6, 12)
    }
    fn grid_size(&self) -> UVec2 {
        UVec2::new(40, 20)
    }
    fn pass_timings(&self) -> &[(&'static str, Duration)] {
        &[]
    }
    fn request_reload(&mut self, _app: &mut App) {}
    fn inspect_cell_at(&self, _gpu: &GpuContext, _cell_xy: UVec2) -> Option<CellInspectPayload> {
        None
    }
    fn ui_readability_snapshot(&self) -> Option<(CellBuffer, Vec<[u8; 4]>)> {
        None
    }
}

#[test]
fn headless_editor_frame_renders_and_resizes_cleanly() {
    let Ok(gpu) = GpuContext::new(&GpuConfig::default()) else {
        tracing::warn!("no GPU adapter available; skipping headless editor acceptance");
        return;
    };
    let mut app = App::new();
    let mut host = StubHost {
        glyphize: GlyphizeSettings::default(),
        graphics: GraphicsSettings::default(),
        materials: BTreeMap::new(),
        offscreen: None,
    };
    let mut renderer = EguiWgpuRenderer::new(&gpu).expect("egui renderer");
    let egui_ctx = egui::Context::default();
    let mut state = EditorState::new(LogBuffer::new());

    let px1 = run_headless_editor_frame(
        &mut app,
        &mut host,
        &gpu,
        &egui_ctx,
        &mut renderer,
        &mut state,
        UVec2::new(640, 480),
        1.0,
    )
    .expect("frame 1");
    assert_eq!(px1.len(), 640 * 480 * 4);

    let px2 = run_headless_editor_frame(
        &mut app,
        &mut host,
        &gpu,
        &egui_ctx,
        &mut renderer,
        &mut state,
        UVec2::new(800, 600),
        1.0,
    )
    .expect("frame 2 resized");
    assert_eq!(px2.len(), 800 * 600 * 4);
}
