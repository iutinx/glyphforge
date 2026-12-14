//! The glyphize compute pass (docs/architecture.md 9.1–9.6).
//!
//! Turns the lit G-buffer (`lit`, `depth`, `material`, `emissive`) into a
//! GPU-owned `cells.world` storage buffer of [`GpuCell`]s using the
//! [`MaterialTable`] and baked [`GlyphDesc`] descriptors.

use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use gf_cellgrid::{CellHistory, GlyphDesc, GlyphizeSettings, GpuCell};
use gf_gpu::{FrameTimer, GpuContext, ShaderLibrary};
use wgpu::{
    BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, Buffer, BufferBindingType,
    BufferDescriptor, BufferUsages, CommandEncoder, ComputePassDescriptor, ComputePipeline,
    ComputePipelineDescriptor, Device, MapMode, PipelineCompilationOptions,
    PipelineLayoutDescriptor, PollType, Queue, ShaderModuleDescriptor, ShaderStages,
    TextureSampleType, TextureView, TextureViewDimension,
};

use crate::error::RenderError;
use crate::material::GpuMaterial;

/// Name of the glyphize compute shader in [`ShaderLibrary`].
pub const GLYPHIZE_SHADER_NAME: &str = "glyphize";

const SHADER_BODY: &str = include_str!("shaders/glyphize.wgsl");

/// Composes the glyphize WGSL source with the generated `Cell` struct.
#[must_use]
pub fn shader_source() -> String {
    let mut source = gf_cellgrid::cell::gpu_cell_wgsl();
    source.push('\n');
    source.push_str(SHADER_BODY);
    source
}

/// GPU uniforms for [`GlyphizePass`], 16-byte aligned (80 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct GlyphizeUniforms {
    /// Grid width in cells.
    pub cols: u32,
    /// Grid height in cells.
    pub rows: u32,
    /// G-buffer width in pixels.
    pub tex_w: u32,
    /// G-buffer height in pixels.
    pub tex_h: u32,
    /// Cell width in pixels.
    pub cell_w: u32,
    /// Cell height in pixels.
    pub cell_h: u32,
    /// Pixel sampling stride within each cell block.
    pub sample_stride: u32,
    /// Number of valid entries in the material table.
    pub material_count: u32,
    /// Power curve applied to luma before ramp lookup.
    pub luma_curve: f32,
    /// Edge threshold for Mode B and the edge overlay.
    pub edge_threshold: f32,
    /// Luma gradient weight in edge strength.
    pub edge_weight_luma: f32,
    /// Material boundary weight in edge strength.
    pub edge_weight_material: f32,
    /// Depth discontinuity weight in edge strength.
    pub edge_weight_depth: f32,
    /// Score hysteresis threshold.
    pub hysteresis: f32,
    /// Motion-gating luma delta threshold.
    pub motion_luma_threshold: f32,
    /// Motion-gating depth delta threshold.
    pub motion_depth_threshold: f32,
    /// Ordered dithering amplitude.
    pub dither_strength: f32,
    /// World-space pixel origin X for dithering.
    pub world_origin_x: f32,
    /// World-space pixel origin Y for dithering.
    pub world_origin_y: f32,
    /// Bit 0: `global_edge_overlay`, bit 1: `reset_history`.
    pub flags: u32,
    /// Elapsed time in seconds for animated materials.
    pub time_secs: f32,
    /// Number of valid entries in `palette` (`0..=32`).
    pub palette_len: u32,
    /// Padding for 16-byte alignment of `palette`.
    pub pad_m5g: [u32; 2],
    /// Linear RGB palette entries (`[r, g, b, 1.0]`).
    pub palette: [[f32; 4]; 32],
}

impl GlyphizeUniforms {
    /// Builds GPU uniforms from [`GlyphizeSettings`] and grid/texture dimensions.
    #[must_use]
    pub fn from_settings(
        settings: &GlyphizeSettings,
        cols: u32,
        rows: u32,
        tex_w: u32,
        tex_h: u32,
        cell_px: [u32; 2],
        material_count: u32,
    ) -> Self {
        let mut flags = 0_u32;
        if settings.global_edge_overlay {
            flags |= 1 << 0;
        }
        if settings.reset_history {
            flags |= 1 << 1;
        }
        let mut palette = [[0.0_f32; 4]; 32];
        let palette_count = usize::from(settings.palette_len).min(32);
        for (i, c) in settings.palette_colors[..palette_count].iter().enumerate() {
            let srgb_to_lin = |v: u8| -> f32 {
                let x = f32::from(v) / 255.0;
                if x <= 0.04045 {
                    x / 12.92
                } else {
                    gf_core::dmath::powf((x + 0.055) / 1.055, 2.4)
                }
            };
            palette[i] = [srgb_to_lin(c.r), srgb_to_lin(c.g), srgb_to_lin(c.b), 1.0];
        }
        Self {
            cols,
            rows,
            tex_w,
            tex_h,
            cell_w: cell_px[0].max(1),
            cell_h: cell_px[1].max(1),
            sample_stride: settings.sample_stride.max(1),
            material_count,
            luma_curve: settings.luma_curve,
            edge_threshold: settings.edge_threshold,
            edge_weight_luma: settings.edge_weight_luma,
            edge_weight_material: settings.edge_weight_material,
            edge_weight_depth: settings.edge_weight_depth,
            hysteresis: settings.hysteresis,
            motion_luma_threshold: settings.motion_luma_threshold,
            motion_depth_threshold: settings.motion_depth_threshold,
            dither_strength: settings.dither_strength,
            world_origin_x: settings.world_origin_px[0],
            world_origin_y: settings.world_origin_px[1],
            flags,
            time_secs: settings.time_secs,
            palette_len: u32::try_from(palette_count).unwrap_or(0),
            pad_m5g: [0; 2],
            palette,
        }
    }
}

/// GPU-owned ping-pong cell buffers (`cells.world` and `cells.world.prev`)
/// plus per-cell temporal history.
pub struct WorldCellBuffers {
    cols: u32,
    rows: u32,
    cells: [Buffer; 2],
    history: [Buffer; 2],
    front: usize,
    needs_reset: bool,
}

impl WorldCellBuffers {
    /// Allocates ping-pong buffers for a `cols x rows` cell grid.
    #[must_use]
    pub fn new(device: &Device, cols: u32, rows: u32) -> Self {
        let (c0, c1, h0, h1) = allocate_pair(device, cols, rows);
        Self {
            cols,
            rows,
            cells: [c0, c1],
            history: [h0, h1],
            front: 0,
            needs_reset: true,
        }
    }

    /// Resizes the buffers if `cols` or `rows` changed, resetting temporal history.
    pub fn resize(&mut self, device: &Device, cols: u32, rows: u32) {
        if self.cols == cols && self.rows == rows {
            return;
        }
        let (c0, c1, h0, h1) = allocate_pair(device, cols, rows);
        self.cols = cols;
        self.rows = rows;
        self.cells = [c0, c1];
        self.history = [h0, h1];
        self.front = 0;
        self.needs_reset = true;
    }

    /// Grid width in cells.
    #[must_use]
    pub const fn cols(&self) -> u32 {
        self.cols
    }

    /// Grid height in cells.
    #[must_use]
    pub const fn rows(&self) -> u32 {
        self.rows
    }

    /// Whether the next frame must ignore temporal history.
    #[must_use]
    pub const fn needs_reset(&self) -> bool {
        self.needs_reset
    }

    /// Marks history as needing a reset on the next dispatch.
    pub fn mark_reset(&mut self) {
        self.needs_reset = true;
    }

    /// The buffer written by the current frame's glyphize pass (`cells.world`).
    #[must_use]
    pub fn current(&self) -> &Buffer {
        &self.cells[self.front]
    }

    /// Ping-pong slot index (`0` or `1`) of [`Self::current`].
    #[must_use]
    pub const fn front_index(&self) -> usize {
        self.front
    }

    /// The cell buffer at ping-pong slot `index % 2`.
    #[must_use]
    pub fn buffer_at(&self, index: usize) -> &Buffer {
        &self.cells[index % 2]
    }

    /// The previous frame's cell buffer (`cells.world.prev`).
    #[must_use]
    pub fn previous(&self) -> &Buffer {
        &self.cells[1 - self.front]
    }

    /// The history buffer written by the current frame.
    #[must_use]
    pub fn current_history(&self) -> &Buffer {
        &self.history[self.front]
    }

    /// The previous frame's history buffer.
    #[must_use]
    pub fn previous_history(&self) -> &Buffer {
        &self.history[1 - self.front]
    }

    /// Advances the ping-pong index after a frame has been dispatched.
    pub fn swap_history(&mut self) {
        self.front = 1 - self.front;
        self.needs_reset = false;
    }

    /// Reads back the current `cells.world` buffer synchronously for tests.
    ///
    /// # Panics
    ///
    /// Panics if the GPU buffer cannot be mapped.
    #[must_use]
    pub fn readback_cells(&self, device: &Device, queue: &Queue) -> Vec<GpuCell> {
        let count = (self.cols as usize).saturating_mul(self.rows as usize);
        if count == 0 {
            return Vec::new();
        }
        let byte_len = u64::try_from(count * size_of::<GpuCell>()).unwrap_or(16);
        let staging = device.create_buffer(&BufferDescriptor {
            label: Some("cells.world.readback"),
            size: byte_len,
            usage: BufferUsages::MAP_READ | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("cells.world.readback"),
        });
        encoder.copy_buffer_to_buffer(self.current(), 0, &staging, 0, byte_len);
        queue.submit([encoder.finish()]);

        let slice = staging.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(PollType::wait_indefinitely());
        rx.recv()
            .expect("map callback")
            .expect("buffer map succeeds");

        let mapped = slice.get_mapped_range().expect("mapped range succeeds");
        let cells: Vec<GpuCell> = bytemuck::cast_slice(&mapped).to_vec();
        drop(mapped);
        staging.unmap();
        cells
    }
}

fn allocate_pair(device: &Device, cols: u32, rows: u32) -> (Buffer, Buffer, Buffer, Buffer) {
    let count = (cols as usize).saturating_mul(rows as usize).max(1);
    let cell_bytes = u64::try_from(count * size_of::<GpuCell>()).unwrap_or(16);
    let hist_bytes = u64::try_from(count * size_of::<CellHistory>()).unwrap_or(16);

    let cell_usage = BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST;
    let hist_usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;

    let c0 = device.create_buffer(&BufferDescriptor {
        label: Some("cells.world.0"),
        size: cell_bytes,
        usage: cell_usage,
        mapped_at_creation: false,
    });
    let c1 = device.create_buffer(&BufferDescriptor {
        label: Some("cells.world.1"),
        size: cell_bytes,
        usage: cell_usage,
        mapped_at_creation: false,
    });
    let h0 = device.create_buffer(&BufferDescriptor {
        label: Some("cells.history.0"),
        size: hist_bytes,
        usage: hist_usage,
        mapped_at_creation: false,
    });
    let h1 = device.create_buffer(&BufferDescriptor {
        label: Some("cells.history.1"),
        size: hist_bytes,
        usage: hist_usage,
        mapped_at_creation: false,
    });
    (c0, c1, h0, h1)
}

/// Compute pass turning the lit G-buffer into `cells.world`.
pub struct GlyphizePass {
    device: Device,
    #[allow(dead_code)]
    library: ShaderLibrary,
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    uniforms: Buffer,
    dummy_descriptors: Buffer,
}

/// Inputs bound to [`GlyphizePass::record`].
pub struct GlyphizeRecordCtx<'a> {
    /// Lit HDR colour view (`Rgba16Float`).
    pub lit_view: &'a TextureView,
    /// Depth G-buffer view (`R32Float`).
    pub depth_view: &'a TextureView,
    /// Material ID G-buffer view (`R16Uint`).
    pub material_view: &'a TextureView,
    /// Emissive G-buffer view (`Rgba16Float`).
    pub emissive_view: &'a TextureView,
    /// GPU material table buffer.
    pub material_table: &'a Buffer,
    /// Optional GPU glyph descriptors buffer (`None` binds a dummy 1-element buffer).
    pub descriptors: Option<&'a Buffer>,
    /// Ping-pong world cell buffers.
    pub world_cells: &'a WorldCellBuffers,
    /// Uniform values for this frame.
    pub uniforms: GlyphizeUniforms,
}

impl GlyphizePass {
    /// Creates the compute pass and validates its WGSL shader.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Shader`] if `glyphize.wgsl` fails `naga` validation.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        let source = shader_source();
        library
            .update(GLYPHIZE_SHADER_NAME, &source, context.shader_caps())
            .map_err(|error| RenderError::Shader {
                name: error.name().to_owned(),
                message: error.message().to_owned(),
            })?;

        let device = context.device().clone();
        let layout = create_bind_group_layout(&device);

        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some(GLYPHIZE_SHADER_NAME),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });

        let shader = library
            .get(GLYPHIZE_SHADER_NAME)
            .ok_or_else(|| RenderError::Shader {
                name: GLYPHIZE_SHADER_NAME.to_owned(),
                message: "validated shader missing from library".to_owned(),
            })?;
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(GLYPHIZE_SHADER_NAME),
            source: shader.source(),
        });

        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some(GLYPHIZE_SHADER_NAME),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: PipelineCompilationOptions::default(),
            cache: None,
        });

        let uniforms = device.create_buffer(&BufferDescriptor {
            label: Some("glyphize.uniforms"),
            size: u64::try_from(size_of::<GlyphizeUniforms>()).unwrap_or(80),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let dummy_descriptors = device.create_buffer(&BufferDescriptor {
            label: Some("glyphize.dummy_descriptors"),
            size: u64::try_from(size_of::<GlyphDesc>()).unwrap_or(48),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            device,
            library,
            layout,
            pipeline,
            uniforms,
            dummy_descriptors,
        })
    }

    /// Uploads uniforms and records the glyphize compute dispatch.
    pub fn record(
        &self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        ctx: &GlyphizeRecordCtx<'_>,
        timer: Option<(&FrameTimer, u32)>,
    ) {
        if ctx.uniforms.cols == 0 || ctx.uniforms.rows == 0 {
            return;
        }
        queue.write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&ctx.uniforms));

        let desc_buf = ctx.descriptors.unwrap_or(&self.dummy_descriptors);

        let bind_group = self.device.create_bind_group(&BindGroupDescriptor {
            label: Some(GLYPHIZE_SHADER_NAME),
            layout: &self.layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(ctx.lit_view),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(ctx.depth_view),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: BindingResource::TextureView(ctx.material_view),
                },
                BindGroupEntry {
                    binding: 4,
                    resource: BindingResource::TextureView(ctx.emissive_view),
                },
                BindGroupEntry {
                    binding: 5,
                    resource: ctx.material_table.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 6,
                    resource: desc_buf.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 7,
                    resource: ctx.world_cells.current().as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 8,
                    resource: ctx.world_cells.previous().as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 9,
                    resource: ctx.world_cells.current_history().as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 10,
                    resource: ctx.world_cells.previous_history().as_entire_binding(),
                },
            ],
        });

        let timestamp_writes = timer.and_then(|(t, part)| t.compute_writes(part));
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some(GLYPHIZE_SHADER_NAME),
            timestamp_writes,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        let gx = ctx.uniforms.cols.div_ceil(8);
        let gy = ctx.uniforms.rows.div_ceil(8);
        pass.dispatch_workgroups(gx, gy, 1);
    }
}

fn create_bind_group_layout(device: &Device) -> BindGroupLayout {
    let storage = |read_only: bool, min_bytes: usize| BindGroupLayoutEntry {
        binding: 0,
        visibility: ShaderStages::COMPUTE,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: NonZeroU64::new(u64::try_from(min_bytes).unwrap_or(16)),
        },
        count: None,
    };

    let tex_float = |binding: u32| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::COMPUTE,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: false },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    };

    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some(GLYPHIZE_SHADER_NAME),
        entries: &[
            BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(
                        u64::try_from(size_of::<GlyphizeUniforms>()).unwrap_or(80),
                    ),
                },
                count: None,
            },
            tex_float(1),
            tex_float(2),
            BindGroupLayoutEntry {
                binding: 3,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Uint,
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            tex_float(4),
            BindGroupLayoutEntry {
                binding: 5,
                ..storage(true, size_of::<GpuMaterial>())
            },
            BindGroupLayoutEntry {
                binding: 6,
                ..storage(true, size_of::<GlyphDesc>())
            },
            BindGroupLayoutEntry {
                binding: 7,
                ..storage(false, size_of::<GpuCell>())
            },
            BindGroupLayoutEntry {
                binding: 8,
                ..storage(true, size_of::<GpuCell>())
            },
            BindGroupLayoutEntry {
                binding: 9,
                ..storage(false, size_of::<CellHistory>())
            },
            BindGroupLayoutEntry {
                binding: 10,
                ..storage(true, size_of::<CellHistory>())
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphize_uniforms_is_sixteen_byte_aligned() {
        assert_eq!(size_of::<GlyphizeUniforms>() % 16, 0);
        assert_eq!(size_of::<GlyphizeUniforms>(), 608);
    }
}
