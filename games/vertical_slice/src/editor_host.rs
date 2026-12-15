//! `gf_editor::EditorSceneHost` implementation for `games/vertical_slice`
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
use gf_editor::{CellInspectPayload, EditorError, EditorSceneHost, EditorViewMode, TextureView};
use gf_gpu::GpuContext;
use gf_render::{PipelineViewMode, UiOverlay, WorldPipeline};
use gf_world::GraphicsSettings;

use crate::plugin::SliceRuntime;

/// Hosts the `vertical_slice` *Ruins Outpost* scene inside `gf_editor`'s Scene View.
pub struct VerticalSliceEditorHost {
    rt: Rc<RefCell<SliceRuntime>>,
    pipeline: Option<WorldPipeline>,
    glyphize_settings: GlyphizeSettings,
    graphics_settings: GraphicsSettings,
    materials_map: BTreeMap<String, (PathBuf, GlyphMaterialFile)>,
    last_grid: UVec2,
    timings: Vec<(&'static str, Duration)>,
}

impl VerticalSliceEditorHost {
    pub(crate) fn new(rt: Rc<RefCell<SliceRuntime>>) -> Self {
        let mut materials_map = BTreeMap::new();
        let shared_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/materials");
        let slice_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/materials");
        {
            let borrowed = rt.borrow();
            for mat in &borrowed.materials {
                let slice_path = slice_dir.join(format!("{}.glyphmat.ron", mat.file.id));
                let path = if slice_path.is_file() {
                    slice_path
                } else {
                    shared_dir.join(format!("{}.glyphmat.ron", mat.file.id))
                };
                materials_map.insert(mat.file.id.clone(), (path, mat.file.clone()));
            }
        }
        Self {
            rt,
            pipeline: None,
            glyphize_settings: GlyphizeSettings::default(),
            graphics_settings: GraphicsSettings::default(),
            materials_map,
            last_grid: UVec2::ZERO,
            timings: Vec::new(),
        }
    }
}

impl EditorSceneHost for VerticalSliceEditorHost {
    fn render_viewport(
        &mut self,
        _app: &mut App,
        gpu: &GpuContext,
        viewport_px: UVec2,
        scale_factor: f64,
        mode: EditorViewMode,
    ) -> Result<&TextureView, EditorError> {
        if self.pipeline.is_none() {
            self.pipeline = Some(WorldPipeline::new(gpu)?);
        }
        let pipeline = self
            .pipeline
            .as_mut()
            .ok_or_else(|| EditorError::Platform("world pipeline missing".to_owned()))?;

        let mut rt = self.rt.borrow_mut();
        if rt.world_atlas_dirty
            && let Some(atlas) = rt.world_atlas.as_ref()
        {
            pipeline.set_atlas(gpu, atlas);
            rt.world_atlas_dirty = false;
        }
        if rt.materials_dirty
            && let Some(atlas) = rt.world_atlas.as_ref()
        {
            pipeline.set_materials(gpu, atlas, &rt.materials);
            rt.materials_dirty = false;
        }
        if rt.sheets_dirty {
            pipeline.set_sheets(gpu, &rt.sheets);
            rt.sheets_dirty = false;
        }

        let vp_px = UVec2::new(viewport_px.x.max(64), viewport_px.y.max(64));
        let world_cell_px = if scale_factor >= 1.5 {
            UVec2::new(12, 24)
        } else {
            UVec2::new(6, 12)
        };

        let pmode = match mode {
            EditorViewMode::FinalPicture | EditorViewMode::Glow => PipelineViewMode::FinalPicture,
            EditorViewMode::WorldOnly => PipelineViewMode::WorldOnly,
            EditorViewMode::Albedo => PipelineViewMode::Albedo,
            EditorViewMode::Normal => PipelineViewMode::Normal,
            EditorViewMode::Depth => PipelineViewMode::Depth,
            EditorViewMode::Material => PipelineViewMode::Material,
            EditorViewMode::Emissive => PipelineViewMode::Emissive,
            EditorViewMode::Lit => PipelineViewMode::Lit,
        };

        let rt_mut = &mut *rt;
        let render_world = rt_mut
            .render_world
            .as_ref()
            .ok_or_else(|| EditorError::Platform("render world not yet extracted".to_owned()))?;
        let ui_overlay = rt_mut.ui_buffer.as_ref().map(|buf| UiOverlay {
            buffer: buf,
            cell_px: rt_mut.ui_cell_px,
            origin_px: IVec2::ZERO,
            atlas: rt_mut.ui_atlas.as_ref(),
        });

        let _ = pipeline.render_offscreen(
            gpu,
            vp_px,
            world_cell_px,
            render_world,
            &mut rt_mut.tilesets,
            &mut rt_mut.sheets,
            &mut rt_mut.texture_sets,
            &mut self.glyphize_settings,
            &self.graphics_settings,
            pmode,
            ui_overlay,
        )?;
        self.last_grid = pipeline.last_grid();
        self.timings = pipeline.timings().to_vec();
        pipeline
            .offscreen_view()
            .ok_or_else(|| EditorError::Platform("offscreen view missing".to_owned()))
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

    fn apply_material(&mut self, _gpu: &GpuContext, file: GlyphMaterialFile) {
        if let Some((_, existing)) = self.materials_map.get_mut(&file.id) {
            *existing = file.clone();
        }
        let mut rt = self.rt.borrow_mut();
        if let Some(found) = rt.materials.iter_mut().find(|m| m.file.id == file.id) {
            *found = GlyphMaterialAsset { file };
            rt.materials_dirty = true;
        }
    }

    fn atlas(&self) -> Option<AtlasAsset> {
        self.rt.borrow().world_atlas.clone()
    }

    fn world_cell_px(&self) -> UVec2 {
        UVec2::new(6, 12)
    }

    fn grid_size(&self) -> UVec2 {
        self.last_grid
    }

    fn pass_timings(&self) -> &[(&'static str, Duration)] {
        &self.timings
    }

    fn request_reload(&mut self, app: &mut App) {
        app.assets_mut().poll();
        self.rt.borrow_mut().materials_dirty = true;
    }

    fn inspect_cell_at(&self, _gpu: &GpuContext, _cell_xy: UVec2) -> Option<CellInspectPayload> {
        None
    }

    fn ui_readability_snapshot(&self) -> Option<(CellBuffer, Vec<[u8; 4]>)> {
        let rt = self.rt.borrow();
        let buf = rt.ui_buffer.as_ref()?;
        Some((buf.clone(), vec![[12, 16, 24, 255]]))
    }
}
