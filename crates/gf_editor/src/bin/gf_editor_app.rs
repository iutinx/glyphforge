//! Standalone data-only editor binary (`docs/architecture.md` §13.2).
//!
//! Launches `gf_editor` without linking any game crate so designers and artists
//! can browse atlases, tune `GlyphizeSettings`, edit `.glyphmat.ron` materials,
//! and verify UI readability directly against engine assets.
//!
//! Pass `--headless-smoke` to run one offscreen editor frame and exit `0`
//! (used by CI).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use gf_app::App;
use gf_cellgrid::atlas::{AtlasAsset, AtlasLoader};
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::cell::Cell;
use gf_cellgrid::color::Rgba8;
use gf_cellgrid::glyphize::{GlyphizeInputs, GlyphizeSettings, inspect_cell, reference_glyphize};
use gf_cellgrid::material::{GlyphMaterialAsset, GlyphMaterialFile, GlyphMaterialLoader};
use gf_cellgrid::rasterize;
use gf_core::fixed::Vec2Fx;
use gf_core::glam::UVec2;
use gf_core::logging::LogBuffer;
use gf_editor::{
    CellInspectPayload, EditorApp, EditorError, EditorSceneHost, EditorState, EditorViewMode,
    EguiWgpuRenderer, run_headless_editor_frame,
};
use gf_gpu::GpuContext;
use gf_gpu::config::GpuConfig;
use gf_render::Offscreen;
use gf_world::components::{Light25, LightKind, Transform25};
use gf_world::{Camera25, GraphicsSettings};

struct DataOnlyPreviewHost {
    atlas: Option<AtlasAsset>,
    materials: BTreeMap<String, (PathBuf, GlyphMaterialFile)>,
    glyphize: GlyphizeSettings,
    graphics: GraphicsSettings,
    offscreen: Option<Offscreen>,
    last_grid: UVec2,
    timings: Vec<(&'static str, Duration)>,
}

impl DataOnlyPreviewHost {
    fn new(app: &mut App) -> Self {
        app.assets_mut().add_loader(Box::new(AtlasLoader));
        app.assets_mut().add_loader(Box::new(GlyphMaterialLoader));

        let atlas_path = Path::new("assets/fonts/bake/atlas_6x12.atlas.ron");
        let atlas = if atlas_path.exists() {
            let h = app.assets_mut().load::<AtlasAsset>(atlas_path);
            app.assets().get(&h).cloned()
        } else {
            None
        };

        let mut materials = BTreeMap::new();
        let mat_dir = Path::new("assets/materials");
        if let Ok(entries) = std::fs::read_dir(mat_dir) {
            let mut paths: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "ron"))
                .collect();
            paths.sort();
            for path in paths {
                let h = app.assets_mut().load::<GlyphMaterialAsset>(&path);
                if let Some(asset) = app.assets().get(&h).cloned() {
                    materials.insert(asset.file.id.clone(), (path, asset.file));
                }
            }
        }

        app.spawn((Camera25::default(), Transform25::at(Vec2Fx::new(0, 0))));
        app.spawn((
            Transform25::at(Vec2Fx::new(512, 512)),
            Light25 {
                kind: LightKind::Point,
                radius: 1536,
                intensity: 220,
                colour: Rgba8::new(255, 220, 160, 255),
                ground_colour: None,
            },
        ));

        Self {
            atlas,
            materials,
            glyphize: GlyphizeSettings::default(),
            graphics: GraphicsSettings::default(),
            offscreen: None,
            last_grid: UVec2::new(40, 20),
            timings: Vec::new(),
        }
    }
}

impl EditorSceneHost for DataOnlyPreviewHost {
    #[allow(clippy::cast_precision_loss)]
    fn render_viewport(
        &mut self,
        _app: &mut App,
        gpu: &GpuContext,
        viewport_px: UVec2,
        _scale_factor: f64,
        _mode: EditorViewMode,
    ) -> Result<&wgpu::TextureView, EditorError> {
        let vp_px = UVec2::new(viewport_px.x.max(64), viewport_px.y.max(64));
        if self.offscreen.as_ref().is_none_or(|o| o.size() != vp_px) {
            self.offscreen = Some(Offscreen::new_with_usage(
                gpu.device(),
                vp_px,
                wgpu::TextureFormat::Rgba8UnormSrgb,
                wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::TEXTURE_BINDING,
            ));
        }

        let t0 = std::time::Instant::now();
        if let Some(atlas) = &self.atlas
            && let Some(offscreen) = &self.offscreen
        {
            let cw = atlas.file.atlas.cell_px.x.max(1);
            let ch = atlas.file.atlas.cell_px.y.max(1);
            let cols = (vp_px.x / cw).max(1);
            let rows = (vp_px.y / ch).max(1);
            self.last_grid = UVec2::new(cols, rows);
            let w = cols * cw;
            let h = rows * ch;
            let total = (w * h) as usize;
            let mut lit = Vec::with_capacity(total);
            for py in 0..h {
                for px in 0..w {
                    let u = (px as f32) / (w as f32);
                    let v = (py as f32) / (h as f32);
                    lit.push([u * 0.8 + 0.1, v * 0.7 + 0.1, 0.5, 1.0]);
                }
            }
            let depth = vec![1.0_f32; total];
            let material = vec![0_u16; total];
            let resolved: Vec<_> = self
                .materials
                .values()
                .map(|(_, f)| {
                    GlyphMaterialAsset { file: f.clone() }
                        .resolve(atlas.table())
                        .0
                })
                .collect();
            let placeholder = atlas.table().lookup_or_fallback('?').map_or(0, |e| e.index);
            let inputs = GlyphizeInputs {
                width: w,
                height: h,
                cell_px: [cw, ch],
                lit: &lit,
                depth: &depth,
                material: &material,
                emissive: &[],
                materials: &resolved,
                placeholder_glyph: placeholder,
                descriptors: &atlas.descriptors,
                prev_cells: None,
                prev_history: None,
            };
            let buf = reference_glyphize(&inputs, &self.glyphize);
            let rgba = rasterize(&buf, atlas);
            let mut padded_rgba = vec![0_u8; (vp_px.x * vp_px.y * 4) as usize];
            let copy_w = w.min(vp_px.x) as usize;
            let copy_h = h.min(vp_px.y) as usize;
            for y in 0..copy_h {
                let src_row = &rgba.pixels()[y * (w as usize) * 4..(y * (w as usize) + copy_w) * 4];
                let dst_row = &mut padded_rgba
                    [y * (vp_px.x as usize) * 4..(y * (vp_px.x as usize) + copy_w) * 4];
                dst_row.copy_from_slice(src_row);
            }
            gpu.queue().write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: offscreen.texture(),
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &padded_rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(vp_px.x * 4),
                    rows_per_image: Some(vp_px.y),
                },
                wgpu::Extent3d {
                    width: vp_px.x,
                    height: vp_px.y,
                    depth_or_array_layers: 1,
                },
            );
        }
        self.timings = vec![("cpu_preview", t0.elapsed())];

        Ok(self
            .offscreen
            .as_ref()
            .ok_or_else(|| EditorError::Platform("offscreen missing".to_owned()))?
            .view())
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
        Some(PathBuf::from("assets/settings/graphics.settings.ron"))
    }

    fn materials(&self) -> &BTreeMap<String, (PathBuf, GlyphMaterialFile)> {
        &self.materials
    }

    fn apply_material(&mut self, _gpu: &GpuContext, file: GlyphMaterialFile) {
        if let Some((_, existing)) = self.materials.get_mut(&file.id) {
            *existing = file;
        }
    }

    fn atlas(&self) -> Option<AtlasAsset> {
        self.atlas.clone()
    }

    fn world_cell_px(&self) -> UVec2 {
        self.atlas
            .as_ref()
            .map_or(UVec2::new(6, 12), |a| a.file.atlas.cell_px)
    }

    fn grid_size(&self) -> UVec2 {
        self.last_grid
    }

    fn pass_timings(&self) -> &[(&'static str, Duration)] {
        &self.timings
    }

    fn request_reload(&mut self, _app: &mut App) {}

    #[allow(clippy::cast_precision_loss)]
    fn inspect_cell_at(&self, _gpu: &GpuContext, cell_xy: UVec2) -> Option<CellInspectPayload> {
        let atlas = self.atlas.as_ref()?;
        let cw = atlas.file.atlas.cell_px.x.max(1);
        let ch = atlas.file.atlas.cell_px.y.max(1);
        let cols = self.last_grid.x.max(1);
        let rows = self.last_grid.y.max(1);
        let w = cols * cw;
        let h = rows * ch;
        let total = (w * h) as usize;
        let mut lit = Vec::with_capacity(total);
        for py in 0..h {
            for px in 0..w {
                let u = (px as f32) / (w as f32);
                let v = (py as f32) / (h as f32);
                lit.push([u * 0.8 + 0.1, v * 0.7 + 0.1, 0.5, 1.0]);
            }
        }
        let depth = vec![1.0_f32; total];
        let material = vec![0_u16; total];
        let resolved: Vec<_> = self
            .materials
            .values()
            .map(|(_, f)| {
                GlyphMaterialAsset { file: f.clone() }
                    .resolve(atlas.table())
                    .0
            })
            .collect();
        let placeholder = atlas.table().lookup_or_fallback('?').map_or(0, |e| e.index);
        let inputs = GlyphizeInputs {
            width: w,
            height: h,
            cell_px: [cw, ch],
            lit: &lit,
            depth: &depth,
            material: &material,
            emissive: &[],
            materials: &resolved,
            placeholder_glyph: placeholder,
            descriptors: &atlas.descriptors,
            prev_cells: None,
            prev_history: None,
        };
        let inspected = inspect_cell(&inputs, &self.glyphize, cell_xy.x, cell_xy.y)?;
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
        let mut buf = CellBuffer::new(20, 4);
        buf.set_cell(
            0,
            0,
            Cell {
                glyph: 1,
                fg: Rgba8::WHITE,
                bg: Rgba8::new(5, 7, 13, 220),
                ..Cell::default()
            },
        );
        Some((buf, vec![[12, 16, 24, 255]]))
    }
}

fn main() -> ExitCode {
    let log_buffer = LogBuffer::new();
    let _ = gf_core::logging::init_with_buffer("info", log_buffer.clone());

    let headless_smoke = std::env::args().any(|a| a == "--headless-smoke");
    let mut app = App::new();
    let mut host = DataOnlyPreviewHost::new(&mut app);

    if headless_smoke {
        let Ok(gpu) = GpuContext::new(&GpuConfig::default()) else {
            tracing::warn!("no GPU adapter available; skipping headless smoke");
            return ExitCode::SUCCESS;
        };
        let mut renderer = match EguiWgpuRenderer::new(&gpu) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::FAILURE;
            }
        };
        let egui_ctx = egui::Context::default();
        let mut state = EditorState::new(log_buffer);
        return match run_headless_editor_frame(
            &mut app,
            &mut host,
            &gpu,
            &egui_ctx,
            &mut renderer,
            &mut state,
            UVec2::new(800, 600),
            1.0,
        ) {
            Ok(pixels) => {
                assert_eq!(pixels.len(), 800 * 600 * 4);
                tracing::info!("gf_editor_app --headless-smoke passed");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let editor = EditorApp::new(
        "Glyphforge Data Editor",
        app,
        Box::new(host),
        GpuConfig::default(),
        log_buffer,
    );
    match editor.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
