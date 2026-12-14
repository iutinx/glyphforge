//! Cell-space compute effects (`RenderPhase::CellFx`).
//!
//! Reads `cells.world` and writes a separate `cells.world.fx` scratch buffer
//! so temporal hysteresis in `WorldCellBuffers` is never corrupted.

use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use gf_core::glam::UVec2;
use gf_gpu::{FrameTimer, GpuContext, ShaderLibrary};
use gf_world::settings::GraphicsSettings;
use wgpu::{
    BindGroupLayout, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages,
    CommandEncoder, ComputePassDescriptor, ComputePipeline, ComputePipelineDescriptor, Device,
    PipelineCompilationOptions, PipelineLayoutDescriptor, Queue, ShaderModuleDescriptor,
    ShaderStages,
};

use crate::error::RenderError;

/// Shader name in [`ShaderLibrary`].
pub const SHADER_NAME: &str = "cell_fx";

const PASS_BODY: &str = include_str!("shaders/cell_fx.wgsl");

/// Full WGSL source of the cell-FX pass (prepended with `gf_cellgrid`'s `Cell`).
#[must_use]
pub fn shader_source() -> String {
    let mut source = gf_cellgrid::cell::gpu_cell_wgsl();
    source.push('\n');
    source.push_str(PASS_BODY);
    source
}

/// Runtime parameters for [`CellFxPass`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellFxParams {
    /// Horizontal wave amplitude in cells (0.0 = disabled).
    pub wave_amp_cells: f32,
    /// Spatial wave frequency across rows.
    pub wave_freq: f32,
    /// Temporal wave speed (radians/sec).
    pub wave_speed: f32,
    /// Dissolve fraction (`0.0..=1.0`, `0.0` = disabled).
    pub dissolve: f32,
    /// Deterministic seed for dissolve pattern.
    pub seed: u32,
}

impl Default for CellFxParams {
    fn default() -> Self {
        Self {
            wave_amp_cells: 0.0,
            wave_freq: 0.35,
            wave_speed: 3.0,
            dissolve: 0.0,
            seed: 1,
        }
    }
}

/// GPU uniform layout for `cell_fx.wgsl` (32 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CellFxUniforms {
    /// Grid dimensions `(cols, rows)`.
    pub grid: [u32; 2],
    /// Elapsed time in seconds.
    pub time: f32,
    /// Effective wave amplitude in cells.
    pub wave_amp_cells: f32,
    /// Spatial wave frequency.
    pub wave_freq: f32,
    /// Temporal wave speed.
    pub wave_speed: f32,
    /// Effective dissolve fraction (`0.0..=1.0`).
    pub dissolve: f32,
    /// Dissolve pattern seed.
    pub seed: u32,
}

/// Context passed to [`CellFxPass::record_or_passthrough`].
pub struct CellFxRecordCtx<'a> {
    /// Input cell buffer (`cells.world`).
    pub cells_in: &'a Buffer,
    /// Grid dimensions `(cols, rows)`.
    pub grid: UVec2,
    /// Effect parameters.
    pub params: &'a CellFxParams,
    /// Presentation and accessibility settings.
    pub settings: &'a GraphicsSettings,
    /// Elapsed frame time in seconds.
    pub time_secs: f32,
    /// Optional GPU frame timer.
    pub timer: Option<&'a FrameTimer>,
    /// Profiler part index.
    pub part: u32,
}

/// Compute pass applying wave distortion and dissolve to a cell buffer.
pub struct CellFxPass {
    device: Device,
    layout: BindGroupLayout,
    pipeline: ComputePipeline,
    uniform_buffer: Buffer,
    out_buffer: Option<Buffer>,
    out_capacity_cells: u64,
}

impl CellFxPass {
    /// Creates and validates the cell-FX compute pass.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Shader`] if `cell_fx.wgsl` fails `naga` validation.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        let source = shader_source();
        library
            .update(SHADER_NAME, &source, context.shader_caps())
            .map_err(|error| RenderError::Shader {
                name: error.name().to_owned(),
                message: error.message().to_owned(),
            })?;

        let device = context.device().clone();
        let cell_size = u64::try_from(std::mem::size_of::<gf_cellgrid::GpuCell>()).unwrap_or(16);

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(SHADER_NAME),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            u64::try_from(std::mem::size_of::<CellFxUniforms>()).unwrap_or(32),
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(cell_size),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(cell_size),
                    },
                    count: None,
                },
            ],
        });

        let shader_source = library
            .get(SHADER_NAME)
            .ok_or_else(|| RenderError::MissingShader {
                name: SHADER_NAME.to_owned(),
            })?
            .source();
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(SHADER_NAME),
            source: shader_source,
        });
        let pipeline_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some(SHADER_NAME),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: Some(SHADER_NAME),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("cs_cell_fx"),
            compilation_options: PipelineCompilationOptions::default(),
            cache: None,
        });

        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("cell_fx_uniforms"),
            size: u64::try_from(std::mem::size_of::<CellFxUniforms>()).unwrap_or(32),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            device,
            layout,
            pipeline,
            uniform_buffer,
            out_buffer: None,
            out_capacity_cells: 0,
        })
    }

    /// Returns the internal `cells.world.fx` buffer, if allocated.
    #[must_use]
    pub const fn output_buffer(&self) -> Option<&Buffer> {
        self.out_buffer.as_ref()
    }

    /// Returns `true` when any cell-FX effect is active under `settings`.
    #[must_use]
    pub fn is_active(params: &CellFxParams, settings: &GraphicsSettings) -> bool {
        let wave = (params.wave_amp_cells * settings.effective_motion_intensity()).abs();
        let dissolve = params.dissolve.clamp(0.0, 1.0) * settings.effects_intensity.clamp(0.0, 1.0);
        wave > 1e-4 || dissolve > 1e-4
    }

    /// Dispatches `CellFxPass` into `cells.world.fx` when active, or returns
    /// `ctx.cells_in` directly with zero GPU work when inactive.
    pub fn record_or_passthrough<'a>(
        &'a mut self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        ctx: &CellFxRecordCtx<'a>,
    ) -> &'a Buffer {
        if ctx.grid.x == 0 || ctx.grid.y == 0 || !Self::is_active(ctx.params, ctx.settings) {
            return ctx.cells_in;
        }

        let cell_count = u64::from(ctx.grid.x) * u64::from(ctx.grid.y);
        if self.out_buffer.is_none() || self.out_capacity_cells < cell_count {
            let cell_size =
                u64::try_from(std::mem::size_of::<gf_cellgrid::GpuCell>()).unwrap_or(16);
            let buf = self.device.create_buffer(&BufferDescriptor {
                label: Some("cells.world.fx"),
                size: (cell_count * cell_size).max(cell_size),
                usage: BufferUsages::STORAGE | BufferUsages::COPY_SRC | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.out_buffer = Some(buf);
            self.out_capacity_cells = cell_count;
        }

        let Some(out_buf) = self.out_buffer.as_ref() else {
            return ctx.cells_in;
        };
        let uniforms = CellFxUniforms {
            grid: [ctx.grid.x, ctx.grid.y],
            time: ctx.time_secs,
            wave_amp_cells: ctx.params.wave_amp_cells * ctx.settings.effective_motion_intensity(),
            wave_freq: ctx.params.wave_freq,
            wave_speed: ctx.params.wave_speed,
            dissolve: ctx.params.dissolve.clamp(0.0, 1.0)
                * ctx.settings.effects_intensity.clamp(0.0, 1.0),
            seed: ctx.params.seed,
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("cell_fx_bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: ctx.cells_in.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: out_buf.as_entire_binding(),
                },
            ],
        });

        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some(SHADER_NAME),
            timestamp_writes: ctx.timer.and_then(|t| t.compute_writes(ctx.part)),
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(ctx.grid.x.div_ceil(8), ctx.grid.y.div_ceil(8), 1);

        out_buf
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_fx_uniforms_size_and_alignment() {
        assert_eq!(std::mem::size_of::<CellFxUniforms>(), 32);
        assert_eq!(std::mem::align_of::<CellFxUniforms>(), 4);
    }

    #[test]
    fn reduce_motion_disables_wave_but_keeps_dissolve() {
        let settings = GraphicsSettings {
            reduce_motion: true,
            effects_intensity: 1.0,
            ..Default::default()
        };
        let wave_only = CellFxParams {
            wave_amp_cells: 2.0,
            ..Default::default()
        };
        assert!(!CellFxPass::is_active(&wave_only, &settings));

        let with_dissolve = CellFxParams {
            dissolve: 0.5,
            ..Default::default()
        };
        assert!(CellFxPass::is_active(&with_dissolve, &settings));
    }
}
