//! Reusable multi-pass 2.5D glyph rendering pipeline (`WorldPipeline`).
//!
//! Orchestrates `ScenePass -> LightingPass -> GlyphizePass -> PresentPass (HDR)
//! -> FreeGlyphPass -> GlowPass -> PostFinalPass -> UI overlay` into either a
//! windowed surface view or an offscreen sampled texture (`Offscreen::new_sampled`).

use std::time::{Duration, Instant};

use gf_cellgrid::atlas::AtlasAsset;
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::glyphize::GlyphizeSettings;
use gf_cellgrid::material::GlyphMaterialAsset;
use gf_core::glam::{IVec2, UVec2};
use gf_gpu::GpuContext;
use gf_world::GraphicsSettings;

use crate::error::RenderError;
use crate::extract::{ExtractedCamera, RenderWorld};
use crate::gbuffer::{DepthBuffer, GBuffer, GBufferTarget};
use crate::glow::{GlowPass, GlowRecordCtx, WORLD_HDR_FORMAT, WorldColorTarget};
use crate::glyphize::{GlyphizePass, GlyphizeRecordCtx, GlyphizeUniforms, WorldCellBuffers};
use crate::lighting::{LightingPass, LitTarget};
use crate::material::{MaterialRegistry, MaterialTable};
use crate::mesh::{MeshBuffers, Meshes};
use crate::mesh_pass::{MeshDraw, MeshInstanceGpu, MeshPass};
use crate::offscreen::Offscreen;
use crate::particles::{FreeGlyphPass, ParticleSystem};
use crate::post_final::{PostFinalParams, PostFinalPass, PostFinalRecordCtx};
use crate::present::{Layer, PresentPass};
use crate::scene::SceneFrame;
use crate::scene::{ScenePass, build_scene};
use crate::shake::ScreenShake;
use crate::sheet::{SheetTexture, Sheets};
use crate::texture_set::{TextureSetTexture, TextureSets};
use crate::tileset::Tilesets;
use crate::uniforms::LayerUniforms;
use crate::upload::{AtlasTexture, GlyphDescBuffer};
use crate::viewer::{ViewMode, ViewPass};
use crate::water::{VisibilityTarget, WaterMask, WaterPass};

/// The targets the water leaves: the shaded colour, which the glyphize
/// reads in place of the lit one, and the visibility of every pixel.
struct WaterTargets {
    lit: LitTarget,
    visibility: VisibilityTarget,
}

/// The views of the water of a frame, for the passes that follow.
///
/// The views are cloned out of the pipeline's targets, so the borrow of
/// the pipeline ends with the water and the glyphize can go on. The
/// visibility view comes with the glyphize that reads it (M13g).
#[derive(Clone)]
struct WaterViews {
    lit: wgpu::TextureView,
}

const DEPTH_VIEW_SCALE: f32 = 1.0 / 16.0;
const LIT_EXPOSURE: f32 = 1.0;

/// View mode supported by [`WorldPipeline`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PipelineViewMode {
    /// Full glyphized + bloom + post-final + UI overlay composite.
    #[default]
    FinalPicture,
    /// Glyphized world cells only (no bloom/CRT/UI).
    WorldOnly,
    /// Debug G-buffer albedo target.
    Albedo,
    /// Debug G-buffer normal target.
    Normal,
    /// Debug G-buffer depth target.
    Depth,
    /// Debug G-buffer material ID target.
    Material,
    /// Debug G-buffer emissive target.
    Emissive,
    /// Debug G-buffer shadow target.
    Shadow,
    /// Debug HDR lit target (tone-mapped).
    Lit,
}

/// Optional protected UI cell layer drawn after bloom and post-final effects.
#[derive(Clone, Copy)]
pub struct UiOverlay<'a> {
    /// CPU cell buffer for the UI grid.
    pub buffer: &'a CellBuffer,
    /// Logical/physical pixel size of each UI cell.
    pub cell_px: UVec2,
    /// Origin offset in pixels.
    pub origin_px: IVec2,
    /// Optional dedicated UI atlas (falls back to world atlas if `None`).
    pub atlas: Option<&'a AtlasAsset>,
}

/// Reusable 2.5D -> G-buffer -> glyphize -> glow -> post-final -> UI render pipeline.
pub struct WorldPipeline {
    present: PresentPass,
    scene: ScenePass,
    mesh: MeshPass,
    water_pass: WaterPass,
    mesh_buffers: MeshBuffers,
    lighting: LightingPass,
    view: ViewPass,
    glyphize: GlyphizePass,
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
    world_cell_px: UVec2,
    gbuffer: Option<GBuffer>,
    depth: Option<DepthBuffer>,
    lit: Option<LitTarget>,
    /// The lit colour the water leaves, and the visibility the glyphize
    /// fades with: only when the frame shades a body of water.
    water: Option<WaterTargets>,
    water_mask: Option<WaterMask>,
    water_warned: bool,
    world_color: Option<WorldColorTarget>,
    sheets: SheetTexture,
    texture_sets: TextureSetTexture,
    world_atlas_tex: Option<AtlasTexture>,
    world_atlas_cols: u32,
    world_atlas_cell_px: UVec2,
    ui_atlas_tex: Option<AtlasTexture>,
    ui_atlas_id: Option<u64>,
    ui_layer: Option<Layer>,
    ui_grid: UVec2,
    offscreen: Option<Offscreen>,
    timings: Vec<(&'static str, Duration)>,
    last_grid: UVec2,
}

impl WorldPipeline {
    /// Initializes all GPU passes on `gpu`.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError`] if shader compilation or pipeline creation fails.
    pub fn new(gpu: &GpuContext) -> Result<Self, RenderError> {
        let present = PresentPass::new(gpu)?;
        let scene = ScenePass::new(gpu)?;
        let mesh = MeshPass::new(gpu)?;
        let water_pass = WaterPass::new(gpu)?;
        let mesh_buffers = MeshBuffers::new(gpu.device(), gpu.queue(), &Meshes::new());
        let lighting = LightingPass::new(gpu)?;
        let view = ViewPass::new(gpu)?;
        let glyphize = GlyphizePass::new(gpu)?;
        let glow = GlowPass::new(gpu)?;
        let free_glyphs = FreeGlyphPass::new(gpu)?;
        let post_final = PostFinalPass::new(gpu)?;
        let material_table = MaterialTable::new(gpu.device());
        let sheets = SheetTexture::new(gpu.device(), gpu.queue(), &Sheets::new());
        let texture_sets = TextureSetTexture::new(gpu.device(), gpu.queue(), &TextureSets::new());
        Ok(Self {
            present,
            scene,
            mesh,
            water_pass,
            mesh_buffers,
            lighting,
            view,
            glyphize,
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
            world_cell_px: UVec2::ZERO,
            gbuffer: None,
            depth: None,
            lit: None,
            water: None,
            water_mask: None,
            water_warned: false,
            world_color: None,
            sheets,
            texture_sets,
            world_atlas_tex: None,
            world_atlas_cols: 16,
            world_atlas_cell_px: UVec2::new(6, 12),
            ui_atlas_tex: None,
            ui_atlas_id: None,
            ui_layer: None,
            ui_grid: UVec2::ZERO,
            offscreen: None,
            timings: Vec::new(),
            last_grid: UVec2::ZERO,
        })
    }

    /// Uploads the world font atlas coverage and glyph descriptors.
    pub fn set_atlas(&mut self, gpu: &GpuContext, atlas: &AtlasAsset) {
        self.world_atlas_tex = Some(AtlasTexture::new(
            gpu.device(),
            atlas.file.atlas.size_px,
            atlas.coverage(),
        ));
        self.world_atlas_cols = atlas.file.atlas.cols.max(1);
        self.world_atlas_cell_px = atlas.file.atlas.cell_px;
        self.descriptors = Some(GlyphDescBuffer::new(
            gpu.device(),
            gpu.queue(),
            &atlas.descriptors,
        ));
        self.world_layers = None;
        self.ui_layer = None;
    }

    /// Resolves `materials` against `atlas` and uploads the GPU material table.
    pub fn set_materials(
        &mut self,
        gpu: &GpuContext,
        atlas: &AtlasAsset,
        materials: &[GlyphMaterialAsset],
    ) {
        let fallback_glyph = atlas
            .table()
            .lookup_or_fallback('?')
            .map_or(0, |entry| entry.index);
        let mut reg = MaterialRegistry::new(fallback_glyph);
        for mat in materials {
            let (resolved, _) = mat.resolve(atlas.table());
            reg.register(resolved);
        }
        self.material_table.upload(gpu.queue(), &mut reg);
        self.material_count = u32::try_from(reg.len()).unwrap_or(1);
    }

    /// Re-uploads sprite sheet array textures.
    pub fn set_sheets(&mut self, gpu: &GpuContext, sheets: &Sheets) {
        self.sheets = SheetTexture::new(gpu.device(), gpu.queue(), sheets);
    }

    /// Re-uploads the array textures of the maps of the painted layers.
    ///
    /// The maps of the texture sets are five 2D array textures, one layer
    /// a set (docs/architecture.md 7.3): they are built when the sets
    /// change, and the scene pass binds them.
    pub fn set_texture_sets(&mut self, gpu: &GpuContext, sets: &TextureSets) {
        self.texture_sets = TextureSetTexture::new(gpu.device(), gpu.queue(), sets);
    }

    /// Re-uploads the geometry of the meshes: one vertex buffer and one
    /// index buffer for all of them (ADR 0009).
    ///
    /// The meshes are built when the store changes, the way the sheets
    /// and the texture sets are, and the mesh pass draws the models of a
    /// frame out of them.
    pub fn set_meshes(&mut self, gpu: &GpuContext, meshes: &Meshes) {
        self.mesh_buffers = MeshBuffers::new(gpu.device(), gpu.queue(), meshes);
    }

    /// Mutable access to the cosmetic particle system.
    pub fn particles_mut(&mut self) -> &mut ParticleSystem {
        &mut self.particles
    }

    /// Mutable access to the cosmetic screen-shake controller.
    pub fn shake_mut(&mut self) -> &mut ScreenShake {
        &mut self.shake
    }

    /// Pass timings from the most recent frame.
    #[must_use]
    pub fn timings(&self) -> &[(&'static str, Duration)] {
        &self.timings
    }

    /// World cell grid dimensions from the most recent frame.
    #[must_use]
    pub const fn last_grid(&self) -> UVec2 {
        self.last_grid
    }

    /// Returns the sampled offscreen texture view from the most recent [`Self::render_offscreen`] call.
    #[must_use]
    pub fn offscreen_view(&self) -> Option<&wgpu::TextureView> {
        self.offscreen.as_ref().map(Offscreen::view)
    }

    /// Renders into an internal sampled offscreen texture of `target_px` and returns its view.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError`] if any GPU pass fails.
    #[allow(clippy::too_many_arguments)]
    pub fn render_offscreen(
        &mut self,
        gpu: &GpuContext,
        target_px: UVec2,
        world_cell_px: UVec2,
        render_world: &RenderWorld,
        tilesets: &mut Tilesets,
        sheets: &mut Sheets,
        texture_sets: &mut TextureSets,
        glyphize: &mut GlyphizeSettings,
        graphics: &GraphicsSettings,
        view_mode: PipelineViewMode,
        ui_overlay: Option<UiOverlay<'_>>,
    ) -> Result<&wgpu::TextureView, RenderError> {
        let vp_px = UVec2::new(target_px.x.max(64), target_px.y.max(64));
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        if self.offscreen.as_ref().is_none_or(|o| o.size() != vp_px) {
            self.offscreen = Some(Offscreen::new_sampled(gpu.device(), vp_px, format));
        }

        let offscreen = self.offscreen.take().ok_or_else(|| RenderError::Pipeline {
            message: "offscreen target missing".to_owned(),
        })?;
        let res = self.render_to_view(
            gpu,
            offscreen.view(),
            format,
            vp_px,
            world_cell_px,
            render_world,
            tilesets,
            sheets,
            texture_sets,
            glyphize,
            graphics,
            view_mode,
            ui_overlay,
        );
        self.offscreen = Some(offscreen);
        res?;
        Ok(self
            .offscreen
            .as_ref()
            .ok_or_else(|| RenderError::Pipeline {
                message: "offscreen target missing".to_owned(),
            })?
            .view())
    }

    /// Renders a complete frame into `target_view` of `target_format` and `target_px`.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError`] if any GPU pass fails.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn render_to_view(
        &mut self,
        gpu: &GpuContext,
        target_view: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
        target_px: UVec2,
        world_cell_px: UVec2,
        render_world: &RenderWorld,
        tilesets: &mut Tilesets,
        sheets: &mut Sheets,
        texture_sets: &mut TextureSets,
        glyphize: &mut GlyphizeSettings,
        graphics: &GraphicsSettings,
        view_mode: PipelineViewMode,
        ui_overlay: Option<UiOverlay<'_>>,
    ) -> Result<(), RenderError> {
        let vp_px = UVec2::new(target_px.x.max(1), target_px.y.max(1));
        let cell_px = world_cell_px.max(UVec2::new(1, 1));
        let cols = (vp_px.x / cell_px.x).max(1);
        let rows = (vp_px.y / cell_px.y).max(1);
        let grid = UVec2::new(cols, rows);
        self.last_grid = grid;

        if self.gbuffer.as_ref().is_none_or(|g| g.size() != vp_px) {
            self.gbuffer = Some(GBuffer::new(gpu.device(), vp_px));
        }
        if self.depth.as_ref().is_none_or(|d| d.size() != vp_px) {
            self.depth = Some(DepthBuffer::new(gpu.device(), vp_px));
        }
        if self.lit.as_ref().is_none_or(|l| l.size() != vp_px) {
            self.lit = Some(LitTarget::new(gpu.device(), vp_px));
        }
        if self.world_color.as_ref().is_none_or(|w| w.size() != vp_px) {
            self.world_color = Some(WorldColorTarget::new(gpu.device(), vp_px));
        }

        let Some(gbuffer) = self.gbuffer.as_mut() else {
            return Ok(());
        };
        let Some(depth) = self.depth.as_mut() else {
            return Ok(());
        };
        let Some(lit) = self.lit.as_mut() else {
            return Ok(());
        };
        let Some(world_color) = self.world_color.as_mut() else {
            return Ok(());
        };

        let frame = build_scene(
            render_world,
            Some((vp_px.x, vp_px.y)),
            tilesets,
            sheets,
            Some(&self.sheets),
            texture_sets,
        );

        let t0 = Instant::now();
        self.scene.draw(
            gpu,
            gbuffer,
            &frame,
            &self.sheets,
            &self.texture_sets,
            None,
            0,
        )?;
        let d_scene = t0.elapsed();

        // The models: the depth seed, and then the models themselves,
        // against the depth the tiles and the painted layers wrote
        // (ADR 0009). A frame with no models runs neither pass: the seed
        // is a fullscreen draw and there is nothing for it to sort.
        let t_models = Instant::now();
        if !render_world.meshes.is_empty() {
            let camera = render_world.camera.unwrap_or_default();
            let mut draws: Vec<MeshDraw> = Vec::with_capacity(render_world.meshes.len());
            for mesh in &render_world.meshes {
                let Some(range) = self.mesh_buffers.range_or_warn(mesh.mesh) else {
                    continue;
                };
                draws.push(MeshDraw {
                    instance: MeshInstanceGpu::new(mesh, range),
                    range,
                });
            }
            if !draws.is_empty() {
                self.mesh.draw(
                    gpu,
                    gbuffer,
                    depth,
                    &self.mesh_buffers,
                    &camera,
                    &draws,
                    self.elapsed_secs,
                )?;
            }
        }
        let d_models = t_models.elapsed();

        let camera = render_world.camera.unwrap_or_default();
        let t1 = Instant::now();
        self.lighting
            .draw(gpu, gbuffer, lit, &camera, &render_world.lights, None, 1)?;
        let d_light = t1.elapsed();

        // The water: a post pass over the lit picture, shading what is
        // below the surface (ADR 0009). A scene with no body of water, or
        // a body over no tile, runs neither the pass nor its targets, and
        // the glyphize reads the lit target as it always did.
        let t_water = Instant::now();
        let shaded = shade_water(
            &mut self.water_pass,
            &mut self.water,
            &mut self.water_mask,
            &mut self.water_warned,
            gpu,
            gbuffer,
            lit,
            render_world,
            &frame,
            &camera,
        )?;
        let d_water = t_water.elapsed();
        let lit_view = shaded.as_ref().map_or(lit.view(), |water| &water.lit);

        let debug_view = match view_mode {
            PipelineViewMode::Albedo => {
                Some((gbuffer.view(GBufferTarget::Albedo), ViewMode::Albedo))
            }
            PipelineViewMode::Normal => {
                Some((gbuffer.view(GBufferTarget::Normal), ViewMode::Normal))
            }
            PipelineViewMode::Depth => Some((gbuffer.view(GBufferTarget::Depth), ViewMode::Depth)),
            PipelineViewMode::Material => {
                Some((gbuffer.view(GBufferTarget::Material), ViewMode::Material))
            }
            PipelineViewMode::Emissive => {
                Some((gbuffer.view(GBufferTarget::Emissive), ViewMode::Emissive))
            }
            PipelineViewMode::Shadow => {
                Some((gbuffer.view(GBufferTarget::Shadow), ViewMode::Shadow))
            }
            PipelineViewMode::Lit => Some((lit_view, ViewMode::Lit)),
            PipelineViewMode::FinalPicture | PipelineViewMode::WorldOnly => None,
        };

        if let Some((src, vmode)) = debug_view {
            self.view.draw(
                gpu,
                target_view,
                src,
                vmode,
                DEPTH_VIEW_SCALE,
                LIT_EXPOSURE,
                target_format,
            )?;
            self.timings = vec![
                ("scene", d_scene),
                ("meshes", d_models),
                ("lighting", d_light),
                ("water", d_water),
            ];
            return Ok(());
        }

        let (Some(world_atlas_tex), Some(descriptors)) =
            (self.world_atlas_tex.as_ref(), self.descriptors.as_ref())
        else {
            // Fail-soft fallback: draw UI overlay if present even before world atlas arrives.
            if let Some(ui) = ui_overlay
                && let Some(ui_atlas) = ui.atlas
            {
                let mut encoder =
                    gpu.device()
                        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("world_pipeline_ui_only"),
                        });
                self.draw_ui_overlay(gpu, &mut encoder, target_view, target_format, ui, ui_atlas)?;
                gpu.queue().submit([encoder.finish()]);
            }
            self.timings = vec![
                ("scene", d_scene),
                ("meshes", d_models),
                ("lighting", d_light),
            ];
            return Ok(());
        };

        let world_cells = self
            .world_cells
            .get_or_insert_with(|| WorldCellBuffers::new(gpu.device(), cols, rows));
        world_cells.resize(gpu.device(), cols, rows);

        let dt = 1.0_f32 / 60.0;
        let shake_offset = self.shake.step(dt, graphics);
        self.particles.step(dt, graphics);
        let mut active_particles = self.particles.to_free_glyphs();
        active_particles.extend(render_world.free_glyphs.iter().copied());
        self.elapsed_secs += dt * graphics.effective_motion_intensity();

        let layer_uniforms = LayerUniforms::new(
            cell_px,
            grid,
            shake_offset,
            self.world_atlas_cols,
            self.world_atlas_cell_px,
        );

        if self.world_layers.is_none() || self.world_grid != grid || self.world_cell_px != cell_px {
            let l0 = self.present.create_external_layer(
                world_atlas_tex,
                grid,
                world_cells.buffer_at(0),
                layer_uniforms,
            )?;
            let l1 = self.present.create_external_layer(
                world_atlas_tex,
                grid,
                world_cells.buffer_at(1),
                layer_uniforms,
            )?;
            self.world_layers = Some([l0, l1]);
            self.world_grid = grid;
            self.world_cell_px = cell_px;
        } else if let Some(layers) = self.world_layers.as_ref() {
            layers[0].upload_uniforms(gpu.queue(), &layer_uniforms);
            layers[1].upload_uniforms(gpu.queue(), &layer_uniforms);
        }

        glyphize.reset_history = world_cells.needs_reset();
        glyphize.time_secs = self.elapsed_secs;
        let uniforms = GlyphizeUniforms::from_settings(
            glyphize,
            cols,
            rows,
            vp_px.x,
            vp_px.y,
            [cell_px.x, cell_px.y],
            self.material_count,
        );

        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("world_pipeline"),
            });

        let t2 = Instant::now();
        self.glyphize.record(
            gpu.queue(),
            &mut encoder,
            &GlyphizeRecordCtx {
                lit_view,
                depth_view: gbuffer.view(GBufferTarget::Depth),
                material_view: gbuffer.view(GBufferTarget::Material),
                emissive_view: gbuffer.view(GBufferTarget::Emissive),
                material_table: self.material_table.buffer(),
                descriptors: Some(descriptors.buffer()),
                world_cells,
                uniforms,
            },
            None,
        );
        let d_glyph = t2.elapsed();

        let Some(world_layers) = self.world_layers.as_ref() else {
            return Ok(());
        };
        let active_layer = &world_layers[world_cells.front_index()];

        if view_mode == PipelineViewMode::WorldOnly {
            let opaque_pipe = self.present.pipeline(target_format)?;
            active_layer.draw(opaque_pipe, &mut encoder, target_view, None);
        } else {
            let hdr_pipe = self.present.pipeline(WORLD_HDR_FORMAT)?;
            active_layer.draw(hdr_pipe, &mut encoder, world_color.view(), None);

            if !active_particles.is_empty() && graphics.effects_intensity > 0.0 {
                self.free_glyphs.record(
                    gpu.queue(),
                    &mut encoder,
                    world_color.view(),
                    WORLD_HDR_FORMAT,
                    vp_px,
                    shake_offset,
                    world_atlas_tex,
                    self.world_atlas_cols,
                    self.world_atlas_cell_px,
                    &active_particles,
                    None,
                    2,
                )?;
            }

            let glow_view = self.glow.record(
                gpu.queue(),
                &mut encoder,
                &GlowRecordCtx {
                    cells: world_cells.current(),
                    grid,
                    cell_px,
                    origin_px: shake_offset,
                    world_color: world_color.view(),
                    emissive: gbuffer.view(GBufferTarget::Emissive),
                    full_size_px: vp_px,
                    settings: graphics,
                    timer: None,
                    part: 3,
                },
            );
            world_cells.swap_history();

            self.post_final.record(
                gpu.queue(),
                &mut encoder,
                &PostFinalRecordCtx {
                    target: target_view,
                    format: target_format,
                    resolution_px: vp_px,
                    world_color: world_color.view(),
                    glow: glow_view,
                    depth: gbuffer.view(GBufferTarget::Depth),
                    settings: graphics,
                    params: &PostFinalParams::default(),
                    time_secs: self.elapsed_secs,
                    timer: None,
                    part: 4,
                },
            )?;

            if let Some(ui) = ui_overlay {
                if let Some(ui_atlas) = ui.atlas {
                    self.draw_ui_overlay(
                        gpu,
                        &mut encoder,
                        target_view,
                        target_format,
                        ui,
                        ui_atlas,
                    )?;
                } else {
                    render_ui_with_atlas(
                        &mut self.present,
                        &mut self.ui_layer,
                        &mut self.ui_grid,
                        gpu,
                        &mut encoder,
                        target_view,
                        target_format,
                        ui,
                        world_atlas_tex,
                        self.world_atlas_cols,
                        self.world_atlas_cell_px,
                    )?;
                }
            }
        }

        gpu.queue().submit([encoder.finish()]);
        if view_mode == PipelineViewMode::WorldOnly
            && let Some(wc) = self.world_cells.as_mut()
        {
            wc.swap_history();
        }
        self.timings = vec![
            ("scene", d_scene),
            ("meshes", d_models),
            ("lighting", d_light),
            ("water", d_water),
            ("glyphize", d_glyph),
        ];
        Ok(())
    }

    fn draw_ui_overlay(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        target_format: wgpu::TextureFormat,
        ui: UiOverlay<'_>,
        atlas: &AtlasAsset,
    ) -> Result<(), RenderError> {
        let key = u64::from(atlas.file.atlas.size_px.x) << 32
            | u64::from(atlas.file.atlas.size_px.y) << 16
            | u64::from(atlas.file.atlas.cols);
        if self.ui_atlas_tex.is_none() || self.ui_atlas_id != Some(key) {
            self.ui_atlas_tex = Some(AtlasTexture::new(
                gpu.device(),
                atlas.file.atlas.size_px,
                atlas.coverage(),
            ));
            self.ui_atlas_id = Some(key);
            self.ui_layer = None;
        }
        let ui_tex = self
            .ui_atlas_tex
            .take()
            .ok_or_else(|| RenderError::Pipeline {
                message: "ui atlas missing".to_owned(),
            })?;
        let res = render_ui_with_atlas(
            &mut self.present,
            &mut self.ui_layer,
            &mut self.ui_grid,
            gpu,
            encoder,
            target_view,
            target_format,
            ui,
            &ui_tex,
            atlas.file.atlas.cols.max(1),
            atlas.file.atlas.cell_px,
        );
        self.ui_atlas_tex = Some(ui_tex);
        res
    }
}

/// Shades the water of a frame, and gives back the views it wrote.
///
/// The mask of the frame is uploaded when it changed, which is what lets
/// the editor paint the lake and see the water follow: the mask is
/// resolved from the tiles every frame and compared, not cached against
/// the scene. A scene of no water, or a body over no tile, shades nothing
/// and the lit target goes to the glyphize as it is.
///
/// The parts of the pipeline are handed over one by one, so that the
/// caller can hold the G-buffer while the water is shaded.
///
/// # Errors
///
/// Returns an error when a pipeline cannot be built.
#[allow(clippy::too_many_arguments)]
fn shade_water(
    pass: &mut WaterPass,
    targets: &mut Option<WaterTargets>,
    mask: &mut Option<WaterMask>,
    warned: &mut bool,
    gpu: &GpuContext,
    gbuffer: &GBuffer,
    lit: &LitTarget,
    render_world: &RenderWorld,
    frame: &SceneFrame,
    camera: &ExtractedCamera,
) -> Result<Option<WaterViews>, RenderError> {
    let Some(body) = render_world.water.first() else {
        return Ok(None);
    };
    if render_world.water.len() > 1 && !*warned {
        tracing::warn!(
            bodies = render_world.water.len(),
            "the scene has more bodies of water than the pass shades; the first is shaded"
        );
        *warned = true;
    }
    let Some(region) = frame.water.as_ref() else {
        return Ok(None);
    };

    let size = gbuffer.size();
    if targets
        .as_ref()
        .is_none_or(|water| water.lit.size() != size)
    {
        *targets = Some(WaterTargets {
            lit: LitTarget::new(gpu.device(), size),
            visibility: VisibilityTarget::new(gpu.device(), size),
        });
    }
    let mask_size = (region.columns, region.rows);
    if mask
        .as_ref()
        .is_none_or(|held| (held.columns, held.rows) != mask_size)
    {
        *mask = Some(WaterMask::new(gpu.device(), gpu.queue(), region));
    } else if let Some(held) = mask.as_ref() {
        held.upload(gpu.queue(), region);
    }

    let water = targets.as_mut().ok_or_else(|| RenderError::Pipeline {
        message: "the water targets are missing".to_owned(),
    })?;
    let held = mask.as_ref().ok_or_else(|| RenderError::Pipeline {
        message: "the water mask is missing".to_owned(),
    })?;
    pass.draw(
        gpu,
        gbuffer,
        lit,
        &water.lit,
        &water.visibility,
        held,
        camera,
        region,
        body,
        &render_world.water_settings,
    )?;
    Ok(Some(WaterViews {
        lit: water.lit.view().clone(),
    }))
}

#[allow(clippy::too_many_arguments)]
fn render_ui_with_atlas(
    present: &mut PresentPass,
    ui_layer: &mut Option<Layer>,
    ui_grid: &mut UVec2,
    gpu: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    target_view: &wgpu::TextureView,
    target_format: wgpu::TextureFormat,
    ui: UiOverlay<'_>,
    atlas_tex: &AtlasTexture,
    atlas_cols: u32,
    atlas_cell_px: UVec2,
) -> Result<(), RenderError> {
    let grid = UVec2::new(ui.buffer.width(), ui.buffer.height());
    if grid.x == 0 || grid.y == 0 {
        return Ok(());
    }
    let uniforms = LayerUniforms::new(
        ui.cell_px.max(UVec2::new(1, 1)),
        grid,
        ui.origin_px,
        atlas_cols,
        atlas_cell_px,
    );
    if ui_layer.is_none() || *ui_grid != grid {
        *ui_layer = Some(present.create_layer(atlas_tex, grid, ui.buffer.as_bytes(), uniforms)?);
        *ui_grid = grid;
    } else if let Some(layer) = ui_layer.as_ref() {
        layer.upload_cells(gpu.queue(), ui.buffer.as_bytes());
        layer.upload_uniforms(gpu.queue(), &uniforms);
    }
    if let Some(layer) = ui_layer.as_ref() {
        let ui_pipe = present.blended_pipeline(target_format)?;
        layer.draw_over(ui_pipe, encoder, target_view, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    use gf_assets::AssetServer;
    use gf_cellgrid::atlas::{AtlasAsset, AtlasLoader};
    use gf_cellgrid::cell::{Cell, CellFlags};
    use gf_cellgrid::color::Rgba8;
    use gf_core::fixed::Vec2Fx;
    use gf_core::ids::SimId;
    use gf_gpu::config::GpuConfig;
    use gf_world::{Light25, LightKind, Orientation25, Projection25};

    use crate::extract::{ExtractedLight, RenderWorld};

    #[test]
    fn world_pipeline_renders_offscreen_with_protected_ui() {
        let Ok(gpu) = GpuContext::new(&GpuConfig::default()) else {
            return;
        };
        let mut pipeline = WorldPipeline::new(&gpu).expect("pipeline");

        let atlas_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/fonts/bake/6x12/glyphs_regular.ron");
        let mut server = AssetServer::new();
        server.add_loader(Box::new(AtlasLoader));
        let handle = server.load::<AtlasAsset>(&atlas_path);
        let atlas = server.get(&handle).expect("load 6x12 atlas").clone();
        let cell_px = atlas.file.cell_px;
        pipeline.set_atlas(&gpu, &atlas);

        let light = Light25 {
            kind: LightKind::Ambient,
            radius: 0,
            intensity: 200,
            colour: Rgba8::new(120, 160, 220, 255),
            ground_colour: None,
        };
        let render_world = RenderWorld {
            camera: Some(crate::extract::ExtractedCamera {
                position: Vec2Fx::ZERO,
                height: 0,
                zoom: 1.0,
                projection: Projection25::default(),
            }),
            tile_layers: Vec::new(),
            painted_layers: Vec::new(),
            sprites: Vec::new(),
            lights: vec![ExtractedLight {
                identity: SimId::new(1),
                kind: light.kind,
                position: Vec2Fx::ZERO,
                height: 64,
                radius: light.radius,
                intensity: light.intensity,
                colour: light.colour,
                orientation: Orientation25::default(),
                ground_colour: light.ground_colour,
            }],
            settings: GraphicsSettings::default(),
            meshes: Vec::new(),
            water: Vec::new(),
            water_settings: gf_world::WaterSettings::default(),
            free_glyphs: Vec::new(),
        };

        let mut ui_buf = CellBuffer::new(10, 4);
        ui_buf.set_cell(
            1,
            1,
            Cell {
                glyph: 1,
                fg: Rgba8::new(255, 255, 255, 255),
                bg: Rgba8::new(20, 30, 60, 255),
                flags: CellFlags::PROTECTED,
            },
        );

        let mut tilesets = Tilesets::new();
        let mut sheets = Sheets::new();
        let mut texture_sets = TextureSets::new();
        let mut glyphize = GlyphizeSettings::default();
        let graphics = GraphicsSettings::default();

        let view = pipeline
            .render_offscreen(
                &gpu,
                UVec2::new(120, 96),
                cell_px,
                &render_world,
                &mut tilesets,
                &mut sheets,
                &mut texture_sets,
                &mut glyphize,
                &graphics,
                PipelineViewMode::FinalPicture,
                Some(UiOverlay {
                    buffer: &ui_buf,
                    cell_px: UVec2::new(6, 12),
                    origin_px: IVec2::ZERO,
                    atlas: Some(&atlas),
                }),
            )
            .expect("render offscreen");
        let _ = view;
        assert_eq!(pipeline.last_grid(), UVec2::new(20, 8));
    }
}
