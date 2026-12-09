//! The world of the spike: the atlas, the layer, and the passes.
//!
//! Both ways of running the spike build one of these: the picture that
//! is written out, and the window that is judged.

use gf_core::glam::{IVec2, UVec2};
use gf_gpu::GpuContext;
use gf_gpu::config::GpuConfig;
use gf_render::{Atlas, AtlasTexture, Layer, LayerUniforms, PresentPass};
use wgpu::{CommandEncoder, TextureFormat, TextureView};

use crate::Options;
use crate::glyphize::{GlyphizeInput, GlyphizePass};
use crate::knobs::Knobs;
use crate::material::{self, Material};
use crate::scene::ScenePass;
use crate::shade::ShadePass;
use crate::snap::Snap;
use crate::ui;

/// The world of the spike.
pub struct World {
    /// The GPU context.
    pub context: GpuContext,
    /// The atlas of the cells.
    atlas: Atlas,
    /// The pass that draws the cells.
    present: PresentPass,
    /// The layer of the world.
    layer: Layer,
    /// The layer of the UI, when there is one.
    ui_layer: Option<Layer>,
    /// The pass that draws the world.
    scene: ScenePass,
    /// The pass that lights it.
    shade: ShadePass,
    /// The pass that turns it into cells.
    glyphize: GlyphizePass,
    /// The cells the glyphize writes into.
    ///
    /// They are the world's own, so that the shimmer can be measured:
    /// the buffer of the layer cannot be read back.
    cells: wgpu::Buffer,
    /// The cells of the last frame, for the hysteresis.
    cells_prev: wgpu::Buffer,
    /// The materials of the world, as they are written.
    table: Vec<Material>,
    /// The knobs of the moment.
    pub knobs: Knobs,
    /// Where the camera looks, in design units.
    pub camera: [f32; 2],
    /// The mode of every material, when it is forced.
    pub mode: Option<material::Mode>,
    /// Whether the edges are laid over the glyph of the cell.
    pub edges: bool,
    /// The time of the scene, in seconds.
    pub time: f32,
    /// How many bits the normal of the G-buffer is written with.
    normal_bits: u32,
    /// How the camera is snapped to the cells.
    pub snap: Snap,
    /// The size of one cell, in pixels.
    cell_px: UVec2,
    /// The size of the world, in pixels.
    size: UVec2,
}

impl World {
    /// Builds the world: the atlas, the layer, and the passes.
    ///
    /// # Errors
    ///
    /// Returns an error when the atlas cannot be read, or when the GPU
    /// cannot be asked for what the world needs.
    pub fn new(options: &Options) -> anyhow::Result<Self> {
        let context = GpuContext::new(&GpuConfig::default())?;
        let device = context.device();

        // The atlas of the cells: the glyphs the ramps are made of.
        let cell_px = options.cell_px;
        let atlas = Atlas::load(&crate::atlas_directory(cell_px), "regular")?;
        let atlas_texture = AtlasTexture::new(device, atlas.file.atlas.size_px, atlas.coverage());
        tracing::info!(
            glyphs = atlas.file.atlas.glyph_count,
            ?cell_px,
            descriptors = atlas.descriptors.len(),
            "the atlas is loaded"
        );

        // The cells of the world.
        let size = options.size;
        let grid = UVec2::new(size.x / cell_px.x, size.y / cell_px.y);
        let uniforms = LayerUniforms::new(
            cell_px,
            grid,
            IVec2::ZERO,
            atlas.file.atlas.cols,
            atlas.file.atlas.cell_px,
        );
        let present = PresentPass::new(&context)?;
        let empty = vec![0_u8; grid.x as usize * grid.y as usize * 16];
        let layer = present.create_layer(&atlas_texture, grid, &empty, uniforms)?;

        // The materials of the world.
        let table = material::table();
        let mut packed = material::pack(&table, atlas.table());
        if let Some(mode) = options.mode {
            // The mode of every material is forced, for the pictures
            // that put the modes side by side.
            material::force(&mut packed.materials, mode);
        }
        if let Some(weights) = options.knobs.weights() {
            material::set_weights(&mut packed.materials, weights);
        }

        // The UI layer: a panel of text over the world, with a cell size
        // of its own.
        let ui_layer = ui_layer(&context, &present, options);

        // The scene, the pass that lights it, and the pass that turns it
        // into cells.
        //
        // The G-buffer is rendered at the size of the picture times the
        // supersample, so that every cell covers more than one texel.
        let scene_size = UVec2::new(
            size.x.saturating_mul(options.supersample),
            size.y.saturating_mul(options.supersample),
        );
        // The cells of the world. The glyphize writes into them, and
        // they are copied into the layer that the present pass draws.
        let (cells, cells_prev) = cell_buffers(&context, grid);

        let scene = ScenePass::new(&context, scene_size, options.octahedral);
        let shade = ShadePass::new(
            &context,
            scene_size,
            scene.albedo_view(),
            scene.normal_view(),
            scene.emissive_view(),
            options.octahedral,
        );
        let glyphize = GlyphizePass::new(
            &context,
            &GlyphizeInput {
                grid,
                cell_px,
                supersample: options.supersample,
                ramps: &packed.ramps,
                table: &packed.materials,
                descriptors: &atlas.descriptors,
                default_mode: options.fallback,
                edge_over: options.edges,
                knobs: &options.knobs,
                cells: &cells,
                cells_prev: &cells_prev,
                lit: shade.lit_view(),
                material_view: scene.material_view(),
                depth_view: scene.depth_view(),
            },
        );

        let mut world = Self {
            context,
            atlas,
            present,
            layer,
            ui_layer,
            scene,
            shade,
            glyphize,
            cells,
            cells_prev,
            table,
            knobs: options.knobs,
            camera: options.camera,
            mode: options.mode,
            edges: options.edges,
            time: options.time,
            normal_bits: options.normal_bits,
            snap: options.snap,
            cell_px,
            size,
        };
        world.apply();
        Ok(world)
    }

    /// Puts the knobs and the mode of the moment on the GPU.
    pub fn apply(&mut self) {
        let materials = self.materials();
        let queue = self.context.queue();
        self.glyphize.set_knobs(queue, &self.knobs, self.edges);
        self.glyphize.set_materials(queue, &materials);
    }

    /// The materials of the world, with the knobs and the mode of the
    /// moment.
    fn materials(&self) -> Vec<material::MaterialGpu> {
        let mut packed = material::pack(&self.table, self.atlas.table());
        if let Some(mode) = self.mode {
            // The mode of every material is forced, for the pictures
            // that put the modes side by side.
            material::force(&mut packed.materials, mode);
        }
        if let Some(weights) = self.knobs.weights() {
            material::set_weights(&mut packed.materials, weights);
        }
        packed.materials
    }

    /// The size of a cell, in the design units of the world.
    ///
    /// The picture is scaled to fit the design, so a cell of twelve by
    /// twenty-four pixels is a different number of design units when
    /// the picture is a different size.
    #[must_use]
    pub fn cell_in_design_units(&self) -> [f32; 2] {
        let scale = f32::from(u16::try_from(self.size.y).unwrap_or(u16::MAX)) / 1440.0;
        [
            f32::from(u16::try_from(self.cell_px.x).unwrap_or(u16::MAX)) / scale,
            f32::from(u16::try_from(self.cell_px.y).unwrap_or(u16::MAX)) / scale,
        ]
    }

    /// Draws the layers of the frame: the world, and the UI over it.
    ///
    /// The UI is drawn over the world, and the effects of the world do
    /// not touch it (architecture.md 12).
    pub fn draw_layers(
        &mut self,
        target: &TextureView,
        format: TextureFormat,
        timer: Option<&gf_gpu::FrameTimer>,
    ) -> anyhow::Result<()> {
        let mut layers = vec![&self.layer];
        if let Some(ui_layer) = &self.ui_layer {
            layers.push(ui_layer);
        }
        self.present
            .draw_layers(&self.context, target, &layers, format, timer, 3)
            .map_err(|error| anyhow::anyhow!(error))
    }

    /// The cells of the world, as they are now.
    #[must_use]
    pub fn cells(&self) -> &wgpu::Buffer {
        &self.cells
    }

    /// Draws the light of the world into a target.
    ///
    /// The world before the glyphize: the banding of a normal is in
    /// here, and nowhere else.
    pub fn draw_lit(&self, encoder: &mut CommandEncoder, target: &TextureView) {
        self.shade.draw_picture(encoder, target);
    }

    /// Draws the world: the scene, the light of it, and the cells.
    ///
    /// The layers of the frame are drawn after this, in their own pass.
    pub fn render(&mut self, encoder: &mut CommandEncoder, timer: Option<&gf_gpu::FrameTimer>) {
        let camera = self.snap.apply(self.camera, self.cell_in_design_units());
        self.scene
            .set_camera(self.context.queue(), camera, self.time, self.normal_bits);
        self.scene.draw(encoder, timer);
        self.shade.draw(encoder, timer);
        self.glyphize.dispatch(encoder, timer);
        // The cells of the world are copied into the layer the present
        // pass draws, and they become the cells of the last frame.
        let size = self.layer.cell_buffer().size();
        encoder.copy_buffer_to_buffer(&self.cells, 0, self.layer.cell_buffer(), 0, size);
        encoder.copy_buffer_to_buffer(&self.cells, 0, &self.cells_prev, 0, size);
    }
}

/// The layer of the UI, and the cells of it.
///
/// The UI has a cell size of its own (architecture.md 12), and the
/// panel is a piece of text over the world.
fn ui_layer(context: &GpuContext, present: &PresentPass, options: &Options) -> Option<Layer> {
    let backplate = options.ui?;
    let device = context.device();
    let atlas = match Atlas::load(&crate::atlas_directory(options.ui_cell_px), "regular") {
        Ok(atlas) => atlas,
        Err(error) => {
            tracing::error!(%error, "the atlas of the UI could not be read");
            return None;
        }
    };
    let texture = AtlasTexture::new(device, atlas.file.atlas.size_px, atlas.coverage());
    let grid = ui::GRID;
    let cells = ui::panel(atlas.table(), grid, backplate);
    let uniforms = LayerUniforms::new(
        options.ui_cell_px,
        grid,
        ui::ORIGIN,
        atlas.file.atlas.cols,
        atlas.file.atlas.cell_px,
    );
    match present.create_layer(&texture, grid, cells.as_bytes(), uniforms) {
        Ok(layer) => Some(layer),
        Err(error) => {
            tracing::error!(%error, "the layer of the UI could not be made");
            None
        }
    }
}

/// The cells of the world, and the cells of the last frame.
///
/// The cells of the last frame start as "there was none", so that the
/// hysteresis has nothing to keep on the first frame.
fn cell_buffers(context: &GpuContext, grid: UVec2) -> (wgpu::Buffer, wgpu::Buffer) {
    let device = context.device();
    let cell_size = u64::try_from(std::mem::size_of::<gf_cellgrid::GpuCell>()).unwrap_or(16);
    let count = u64::from(grid.x) * u64::from(grid.y);
    let size = (count * cell_size).max(cell_size);
    let usage =
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST;

    let cells = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("world cells"),
        size,
        usage,
        mapped_at_creation: false,
    });
    let cells_prev = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("world cells of the last frame"),
        size,
        usage,
        mapped_at_creation: false,
    });

    let empty = vec![0xFF_u8; usize::try_from(size).unwrap_or(0)];
    context.queue().write_buffer(&cells_prev, 0, &empty);

    (cells, cells_prev)
}
