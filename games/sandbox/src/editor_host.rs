//! `gf_editor::EditorSceneHost` implementation for `games/sandbox`
//! (Decision D11, ADR 0007).

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gf_app::App;
use gf_cellgrid::atlas::AtlasAsset;
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::material::{GlyphMaterialAsset, GlyphMaterialFile};
use gf_core::glam::{IVec2, UVec2};
use gf_editor::{CellInspectPayload, EditorError, EditorSceneHost, EditorViewMode};
use gf_gpu::GpuContext;
use gf_render::{
    AtlasTexture, CellFxPass, FreeGlyphPass, GBuffer, GBufferTarget, GlowPass, GlowRecordCtx,
    GlyphDescBuffer, GlyphizePass, GlyphizeRecordCtx, GlyphizeUniforms, Layer, LayerUniforms,
    LightingPass, LitTarget, MaterialRegistry, MaterialTable, Offscreen, ParticleSystem,
    PostFinalParams, PostFinalPass, PostFinalRecordCtx, PresentPass, ScenePass, ScreenShake,
    SheetTexture, TextureSetTexture, ViewMode, ViewPass, WORLD_HDR_FORMAT, WorldCellBuffers,
    WorldColorTarget, build_scene,
};
use gf_world::GraphicsSettings;

use crate::plugin::{DEPTH_VIEW_SCALE, LIT_EXPOSURE, State, load_materials};

struct EditorGpuPasses {
    pass: PresentPass,
    scene: ScenePass,
    lighting: LightingPass,
    view: ViewPass,
    glyphize: GlyphizePass,
    cell_fx: CellFxPass,
    glow: GlowPass,
    free_glyphs: FreeGlyphPass,
    post_final: PostFinalPass,
    particles: ParticleSystem,
    shake: ScreenShake,
    elapsed_secs: f32,
    material_table: MaterialTable,
    material_count: u32,
    descriptors: Option<GlyphDescBuffer>,
    world_cells: Option<WorldCellBuffers>,
    world_layers: Option<[Layer; 2]>,
    world_grid: UVec2,
    gbuffer: Option<GBuffer>,
    lit: Option<LitTarget>,
    world_color: Option<WorldColorTarget>,
    sheets: SheetTexture,
    texture_sets: TextureSetTexture,
    atlas_texture: Option<AtlasTexture>,
    hud_layer: Option<Layer>,
    hud_grid: UVec2,
    offscreen: Option<Offscreen>,
}

impl EditorGpuPasses {
    fn new(context: &GpuContext) -> Result<Self, EditorError> {
        let pass = PresentPass::new(context)?;
        let scene = ScenePass::new(context)?;
        let lighting = LightingPass::new(context)?;
        let view = ViewPass::new(context)?;
        let glyphize = GlyphizePass::new(context)?;
        let cell_fx = CellFxPass::new(context)?;
        let glow = GlowPass::new(context)?;
        let free_glyphs = FreeGlyphPass::new(context)?;
        let post_final = PostFinalPass::new(context)?;
        let material_table = MaterialTable::new(context.device());
        let sheets =
            SheetTexture::new(context.device(), context.queue(), &gf_render::Sheets::new());
        let texture_sets = TextureSetTexture::new(
            context.device(),
            context.queue(),
            &gf_render::TextureSets::new(),
        );
        Ok(Self {
            pass,
            scene,
            lighting,
            view,
            glyphize,
            cell_fx,
            glow,
            free_glyphs,
            post_final,
            particles: ParticleSystem::default(),
            shake: ScreenShake::default(),
            elapsed_secs: 0.0,
            material_table,
            material_count: 1,
            descriptors: None,
            world_cells: None,
            world_layers: None,
            world_grid: UVec2::ZERO,
            gbuffer: None,
            lit: None,
            world_color: None,
            sheets,
            texture_sets,
            atlas_texture: None,
            hud_layer: None,
            hud_grid: UVec2::ZERO,
            offscreen: None,
        })
    }
}

/// Hosts the `sandbox` simulation and render pipeline inside `gf_editor`'s Scene View.
pub(crate) struct SandboxEditorHost {
    state: Rc<RefCell<State>>,
    passes: Option<EditorGpuPasses>,
    glyphize_settings: GlyphizeSettings,
    graphics_settings: GraphicsSettings,
    materials_map: BTreeMap<String, (PathBuf, GlyphMaterialFile)>,
    last_grid: UVec2,
    timings: Vec<(&'static str, Duration)>,
}

impl SandboxEditorHost {
    pub(crate) fn new(state: Rc<RefCell<State>>) -> Self {
        let mut materials_map = BTreeMap::new();
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/materials");
        {
            let borrowed = state.borrow();
            for mat in &borrowed.materials {
                let path = dir.join(format!("{}.glyphmat.ron", mat.file.id));
                materials_map.insert(mat.file.id.clone(), (path, mat.file.clone()));
            }
        }
        Self {
            state,
            passes: None,
            glyphize_settings: GlyphizeSettings::default(),
            graphics_settings: GraphicsSettings::default(),
            materials_map,
            last_grid: UVec2::ZERO,
            timings: Vec::new(),
        }
    }

    fn sync_gpu_resources(&mut self, gpu: &GpuContext) -> Result<(), EditorError> {
        if self.passes.is_none() {
            self.passes = Some(EditorGpuPasses::new(gpu)?);
        }
        let Some(passes) = self.passes.as_mut() else {
            return Ok(());
        };
        let mut st = self.state.borrow_mut();

        if st.sheets_dirty {
            passes.sheets = SheetTexture::new(gpu.device(), gpu.queue(), &st.sheets);
            st.sheets_dirty = false;
        }
        if st.atlas_dirty
            && let Some(atlas) = st.atlas.as_ref()
        {
            passes.atlas_texture = Some(AtlasTexture::new(
                gpu.device(),
                atlas.file.atlas.size_px,
                atlas.coverage(),
            ));
            passes.descriptors = Some(GlyphDescBuffer::new(
                gpu.device(),
                gpu.queue(),
                &atlas.descriptors,
            ));
            passes.hud_layer = None;
            passes.world_layers = None;
            st.atlas_dirty = false;
            st.materials_dirty = true;
        }
        if st.materials_dirty
            && let Some(atlas) = st.atlas.as_ref()
        {
            let fallback_glyph = atlas
                .table()
                .lookup_or_fallback('?')
                .map_or(0, |entry| entry.index);
            let mut reg = MaterialRegistry::new(fallback_glyph);
            for mat in &st.materials {
                let (resolved, _) = mat.resolve(atlas.table());
                reg.register(resolved);
            }
            passes.material_table.upload(gpu.queue(), &mut reg);
            passes.material_count = u32::try_from(reg.len()).unwrap_or(1);
            st.materials_dirty = false;
        }
        Ok(())
    }
}

impl EditorSceneHost for SandboxEditorHost {
    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    fn render_viewport(
        &mut self,
        app: &mut App,
        gpu: &GpuContext,
        viewport_px: UVec2,
        scale_factor: f64,
        mode: EditorViewMode,
    ) -> Result<&wgpu::TextureView, EditorError> {
        let _ = app;
        let _ = scale_factor;
        self.sync_gpu_resources(gpu)?;
        let passes = self
            .passes
            .as_mut()
            .ok_or_else(|| EditorError::Platform("editor passes missing".to_owned()))?;

        let vp_px = UVec2::new(viewport_px.x.max(64), viewport_px.y.max(64));
        if passes.offscreen.as_ref().is_none_or(|o| o.size() != vp_px) {
            passes.offscreen = Some(Offscreen::new_sampled(
                gpu.device(),
                vp_px,
                wgpu::TextureFormat::Rgba8UnormSrgb,
            ));
        }

        let mut st = self.state.borrow_mut();
        let cell_px = st.cell_px.max(UVec2::new(1, 1));
        let cols = (vp_px.x / cell_px.x).max(1);
        let rows = (vp_px.y / cell_px.y).max(1);
        let grid = UVec2::new(cols, rows);
        self.last_grid = grid;

        let target_format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let target_view = passes
            .offscreen
            .as_ref()
            .ok_or_else(|| EditorError::Platform("offscreen missing".to_owned()))?
            .view();

        let Some(render) = st.render_world.take() else {
            return Ok(target_view);
        };

        if passes.gbuffer.as_ref().is_none_or(|g| g.size() != vp_px) {
            passes.gbuffer = Some(GBuffer::new(gpu.device(), vp_px));
        }
        if passes.lit.as_ref().is_none_or(|l| l.size() != vp_px) {
            passes.lit = Some(LitTarget::new(gpu.device(), vp_px));
        }
        if passes
            .world_color
            .as_ref()
            .is_none_or(|w| w.size() != vp_px)
        {
            passes.world_color = Some(WorldColorTarget::new(gpu.device(), vp_px));
        }

        let Some(gbuffer) = passes.gbuffer.as_mut() else {
            return Ok(target_view);
        };
        let Some(lit) = passes.lit.as_mut() else {
            return Ok(target_view);
        };
        let Some(world_color) = passes.world_color.as_mut() else {
            return Ok(target_view);
        };

        let st_mut = &mut *st;
        let frame = build_scene(
            &render,
            Some((vp_px.x, vp_px.y)),
            &mut st_mut.tilesets,
            &mut st_mut.sheets,
            Some(&passes.sheets),
            &mut st_mut.texture_sets,
        );

        let t0 = std::time::Instant::now();
        passes.scene.draw(
            gpu,
            gbuffer,
            &frame,
            &passes.sheets,
            &passes.texture_sets,
            None,
            0,
        )?;
        let d_scene = t0.elapsed();

        let camera = render.camera.unwrap_or_default();
        let t1 = std::time::Instant::now();
        passes
            .lighting
            .draw(gpu, gbuffer, lit, &camera, &render.lights, None, 1)?;
        let d_light = t1.elapsed();

        let view_target = match mode {
            EditorViewMode::Albedo => Some((gbuffer.view(GBufferTarget::Albedo), ViewMode::Albedo)),
            EditorViewMode::Normal => Some((gbuffer.view(GBufferTarget::Normal), ViewMode::Normal)),
            EditorViewMode::Depth => Some((gbuffer.view(GBufferTarget::Depth), ViewMode::Depth)),
            EditorViewMode::Material => {
                Some((gbuffer.view(GBufferTarget::Material), ViewMode::Material))
            }
            EditorViewMode::Emissive => {
                Some((gbuffer.view(GBufferTarget::Emissive), ViewMode::Emissive))
            }
            EditorViewMode::Lit => Some((lit.view(), ViewMode::Lit)),
            EditorViewMode::FinalPicture | EditorViewMode::WorldOnly | EditorViewMode::Glow => None,
        };

        if let Some((src, vmode)) = view_target {
            passes.view.draw(
                gpu,
                target_view,
                src,
                vmode,
                DEPTH_VIEW_SCALE,
                LIT_EXPOSURE,
                target_format,
            )?;
            self.timings = vec![("scene", d_scene), ("lighting", d_light)];
            return Ok(target_view);
        }

        let (Some(atlas_tex), Some(descriptors)) =
            (passes.atlas_texture.as_ref(), passes.descriptors.as_ref())
        else {
            return Ok(target_view);
        };

        let world_cells = passes
            .world_cells
            .get_or_insert_with(|| WorldCellBuffers::new(gpu.device(), cols, rows));
        world_cells.resize(gpu.device(), cols, rows);

        let layer_uniforms = LayerUniforms::new(
            cell_px,
            grid,
            IVec2::ZERO,
            st.atlas.as_ref().map_or(16, |a| a.file.atlas.cols),
            st.atlas.as_ref().map_or(cell_px, |a| a.file.atlas.cell_px),
        );

        if passes.world_layers.is_none() || passes.world_grid != grid {
            let l0 = passes.pass.create_external_layer(
                atlas_tex,
                grid,
                world_cells.buffer_at(0),
                layer_uniforms,
            )?;
            let l1 = passes.pass.create_external_layer(
                atlas_tex,
                grid,
                world_cells.buffer_at(1),
                layer_uniforms,
            )?;
            passes.world_layers = Some([l0, l1]);
            passes.world_grid = grid;
        }

        passes.elapsed_secs +=
            (1.0_f32 / 60.0) * self.graphics_settings.effective_motion_intensity();
        self.glyphize_settings.reset_history = world_cells.needs_reset();
        self.glyphize_settings.time_secs = passes.elapsed_secs;

        let uniforms = GlyphizeUniforms::from_settings(
            &self.glyphize_settings,
            cols,
            rows,
            vp_px.x,
            vp_px.y,
            [cell_px.x, cell_px.y],
            passes.material_count,
        );

        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("editor scene viewport"),
            });

        let t2 = std::time::Instant::now();
        passes.glyphize.record(
            gpu.queue(),
            &mut encoder,
            &GlyphizeRecordCtx {
                lit_view: lit.view(),
                depth_view: gbuffer.view(GBufferTarget::Depth),
                material_view: gbuffer.view(GBufferTarget::Material),
                emissive_view: gbuffer.view(GBufferTarget::Emissive),
                material_table: passes.material_table.buffer(),
                descriptors: Some(descriptors.buffer()),
                world_cells,
                uniforms,
            },
            None,
        );
        let d_glyph = t2.elapsed();

        let _ = (
            &passes.cell_fx,
            &passes.free_glyphs,
            &mut passes.particles,
            &mut passes.shake,
        );

        let Some(world_layers) = passes.world_layers.as_ref() else {
            return Ok(target_view);
        };
        let active_layer = &world_layers[world_cells.front_index()];

        if mode == EditorViewMode::WorldOnly {
            let opaque_pipe = passes.pass.pipeline(target_format)?;
            active_layer.draw(opaque_pipe, &mut encoder, target_view, None);
        } else {
            let hdr_pipe = passes.pass.pipeline(WORLD_HDR_FORMAT)?;
            active_layer.draw(hdr_pipe, &mut encoder, world_color.view(), None);
            let glow_view = passes.glow.record(
                gpu.queue(),
                &mut encoder,
                &GlowRecordCtx {
                    cells: world_cells.current(),
                    grid,
                    cell_px,
                    origin_px: IVec2::ZERO,
                    world_color: world_color.view(),
                    emissive: gbuffer.view(GBufferTarget::Emissive),
                    full_size_px: vp_px,
                    settings: &self.graphics_settings,
                    timer: None,
                    part: 2,
                },
            );
            passes.post_final.record(
                gpu.queue(),
                &mut encoder,
                &PostFinalRecordCtx {
                    target: target_view,
                    format: target_format,
                    resolution_px: vp_px,
                    world_color: world_color.view(),
                    glow: glow_view,
                    depth: gbuffer.view(GBufferTarget::Depth),
                    settings: &self.graphics_settings,
                    params: &PostFinalParams::default(),
                    time_secs: passes.elapsed_secs,
                    timer: None,
                    part: 3,
                },
            )?;

            if let Some(picture) = st.picture.as_ref() {
                if passes.hud_layer.is_none() || passes.hud_grid != picture.visible {
                    passes.hud_layer = Some(passes.pass.create_layer(
                        atlas_tex,
                        picture.visible,
                        picture.buffer.as_bytes(),
                        picture.uniforms,
                    )?);
                    passes.hud_grid = picture.visible;
                } else if let Some(hud) = passes.hud_layer.as_ref() {
                    hud.upload_cells(gpu.queue(), picture.buffer.as_bytes());
                    hud.upload_uniforms(gpu.queue(), &picture.uniforms);
                }
                if let Some(hud) = passes.hud_layer.as_ref() {
                    let ui_pipe = passes.pass.blended_pipeline(target_format)?;
                    hud.draw_over(ui_pipe, &mut encoder, target_view, None);
                }
            }
        }

        gpu.queue().submit([encoder.finish()]);
        world_cells.swap_history();
        self.timings = vec![
            ("scene", d_scene),
            ("lighting", d_light),
            ("glyphize", d_glyph),
        ];
        Ok(target_view)
    }

    fn glyphize_settings(&self) -> &GlyphizeSettings {
        &self.glyphize_settings
    }

    fn glyphize_settings_mut(&mut self) -> &mut GlyphizeSettings {
        &mut self.glyphize_settings
    }

    fn graphics_settings(&self) -> &GraphicsSettings {
        &self.graphics_settings
    }

    fn graphics_settings_mut(&mut self) -> &mut GraphicsSettings {
        &mut self.graphics_settings
    }

    fn graphics_settings_path(&self) -> Option<PathBuf> {
        Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/graphics.settings.ron"))
    }

    fn materials(&self) -> &BTreeMap<String, (PathBuf, GlyphMaterialFile)> {
        &self.materials_map
    }

    fn apply_material(&mut self, gpu: &GpuContext, file: GlyphMaterialFile) {
        let _ = gpu;
        if let Some((_, existing)) = self.materials_map.get_mut(&file.id) {
            *existing = file.clone();
        }
        let mut st = self.state.borrow_mut();
        if let Some(found) = st.materials.iter_mut().find(|m| m.file.id == file.id) {
            *found = GlyphMaterialAsset { file };
            st.materials_dirty = true;
        }
    }

    fn atlas(&self) -> Option<AtlasAsset> {
        self.state.borrow().atlas.clone()
    }

    fn world_cell_px(&self) -> UVec2 {
        self.state.borrow().cell_px
    }

    fn grid_size(&self) -> UVec2 {
        self.last_grid
    }

    fn pass_timings(&self) -> &[(&'static str, Duration)] {
        &self.timings
    }

    fn request_reload(&mut self, app: &mut App) {
        let mut st = self.state.borrow_mut();
        load_materials(app, &mut st);
    }

    #[allow(clippy::too_many_lines)]
    fn inspect_cell_at(&self, gpu: &GpuContext, cell_xy: UVec2) -> Option<CellInspectPayload> {
        let passes = self.passes.as_ref()?;
        let gbuffer = passes.gbuffer.as_ref()?;
        let lit = passes.lit.as_ref()?;
        let st = self.state.borrow();
        let atlas = st.atlas.as_ref()?;
        let size = gbuffer.size();
        let cell_px = st.cell_px.max(UVec2::new(1, 1));

        let lit_bytes =
            gf_render::offscreen::read_texture_block(gpu, lit.texture(), size, 8).ok()?;
        let depth_bytes = gf_render::offscreen::read_texture_block(
            gpu,
            gbuffer.texture(GBufferTarget::Depth),
            size,
            4,
        )
        .ok()?;
        let mat_bytes = gf_render::offscreen::read_texture_block(
            gpu,
            gbuffer.texture(GBufferTarget::Material),
            size,
            2,
        )
        .ok()?;

        let lit_f32: Vec<[f32; 4]> = lit_bytes
            .as_chunks::<8>()
            .0
            .iter()
            .map(|b| {
                [
                    f16_to_f32(u16::from_le_bytes([b[0], b[1]])),
                    f16_to_f32(u16::from_le_bytes([b[2], b[3]])),
                    f16_to_f32(u16::from_le_bytes([b[4], b[5]])),
                    f16_to_f32(u16::from_le_bytes([b[6], b[7]])),
                ]
            })
            .collect();
        let depth_f32: Vec<f32> = depth_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let mat_u16: Vec<u16> = mat_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| u16::from_le_bytes(*b))
            .collect();

        let resolved: Vec<_> = st
            .materials
            .iter()
            .map(|m| m.resolve(atlas.table()).0)
            .collect();
        let placeholder = atlas.table().lookup_or_fallback('?').map_or(0, |e| e.index);

        let inputs = gf_cellgrid::glyphize::GlyphizeInputs {
            width: size.x,
            height: size.y,
            cell_px: [cell_px.x, cell_px.y],
            lit: &lit_f32,
            depth: &depth_f32,
            material: &mat_u16,
            emissive: &[],
            materials: &resolved,
            placeholder_glyph: placeholder,
            descriptors: &atlas.descriptors,
            prev_cells: None,
            prev_history: None,
        };
        let inspected = gf_cellgrid::glyphize::inspect_cell(
            &inputs,
            &self.glyphize_settings,
            cell_xy.x,
            cell_xy.y,
        )?;
        Some(CellInspectPayload {
            cell_xy,
            glyph: inspected.cell.glyph,
            fg: [
                inspected.cell.fg.r,
                inspected.cell.fg.g,
                inspected.cell.fg.b,
                inspected.cell.fg.a,
            ],
            bg: [
                inspected.cell.bg.r,
                inspected.cell.bg.g,
                inspected.cell.bg.b,
                inspected.cell.bg.a,
            ],
            flags: inspected.cell.flags.bits(),
            avg_luma: inspected.avg_luma,
            avg_depth: inspected.avg_depth,
            material_id: inspected.dom_material,
            edge_strength: inspected.edge_strength,
            grid_luma: inspected.grid_luma,
            reason: format!("{:?}", inspected.reason),
            top_candidates: inspected
                .top_candidates
                .into_iter()
                .map(|c| {
                    (
                        c.glyph,
                        c.total_error,
                        c.mean_term,
                        c.shape_term,
                        c.edge_term,
                    )
                })
                .collect(),
        })
    }

    fn ui_readability_snapshot(&self) -> Option<(CellBuffer, Vec<[u8; 4]>)> {
        let st = self.state.borrow();
        let pic = st.picture.as_ref()?;
        Some((pic.buffer.clone(), vec![[12, 16, 24, 255]]))
    }
}

fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits >> 15) << 31;
    let exp = u32::from((bits >> 10) & 0x1F);
    let frac = u32::from(bits & 0x03FF);
    let f32_bits = if exp == 0 {
        if frac == 0 {
            sign
        } else {
            let mut e = 127_u32 - 14;
            let mut m = frac;
            while (m & 0x0400) == 0 {
                m <<= 1;
                e -= 1;
            }
            sign | (e << 23) | ((m & 0x03FF) << 13)
        }
    } else if exp == 31 {
        sign | 0x7F80_0000 | (frac << 13)
    } else {
        sign | ((exp + (127 - 15)) << 23) | (frac << 13)
    };
    f32::from_bits(f32_bits)
}
