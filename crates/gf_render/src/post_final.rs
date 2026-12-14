//! Post-final composite pass (`RenderPhase::PostFinal`).
//!
//! Composites `world_color + glow`, applies optional depth fog, vignette,
//! and optional CRT scanlines/curvature into the final target prior to
//! protected UI layers (`RenderPhase::UiLayer`).

use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use gf_core::glam::UVec2;
use gf_gpu::{FrameTimer, GpuContext, Inputs, PipelineCache, ShaderLibrary};
use gf_world::settings::GraphicsSettings;
use wgpu::{
    BindGroupLayout, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages, Color,
    ColorTargetState, ColorWrites, CommandEncoder, Device, FilterMode, FragmentState, LoadOp,
    MipmapFilterMode, MultisampleState, Operations, PipelineCompilationOptions,
    PipelineLayoutDescriptor, PrimitiveState, Queue, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, Sampler, SamplerBindingType,
    SamplerDescriptor, ShaderModuleDescriptor, ShaderStages, StoreOp, TextureFormat,
    TextureSampleType, TextureView, TextureViewDimension, VertexState,
};

use crate::error::RenderError;

/// Shader name in [`ShaderLibrary`].
pub const SHADER_NAME: &str = "post_final";

const SHADER_BODY: &str = include_str!("shaders/post_final.wgsl");

/// Optional post-processing parameters beyond [`GraphicsSettings`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PostFinalParams {
    /// Edge vignette strength (`0.0` = disabled).
    pub vignette_strength: f32,
    /// Depth fog strength (`0.0` = disabled).
    pub depth_fog_strength: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct PostFinalUniforms {
    glow_strength: f32,
    vignette_strength: f32,
    depth_fog_strength: f32,
    crt_enabled: u32,
    time: f32,
    effects_intensity: f32,
    resolution_px: [f32; 2],
}

/// Inputs required to record [`PostFinalPass`].
pub struct PostFinalRecordCtx<'a> {
    /// Destination surface or offscreen texture view.
    pub target: &'a TextureView,
    /// Destination texture format.
    pub format: TextureFormat,
    /// Target size in physical pixels.
    pub resolution_px: UVec2,
    /// Offscreen HDR `world_color` view.
    pub world_color: &'a TextureView,
    /// Output view from [`crate::GlowPass::record`].
    pub glow: &'a TextureView,
    /// G-buffer depth view (`R32Float`).
    pub depth: &'a TextureView,
    /// Presentation settings.
    pub settings: &'a GraphicsSettings,
    /// Vignette / depth fog parameters.
    pub params: &'a PostFinalParams,
    /// Elapsed frame time in seconds.
    pub time_secs: f32,
    /// Optional GPU frame timer.
    pub timer: Option<&'a FrameTimer>,
    /// Profiler part index.
    pub part: u32,
}

/// Fullscreen post-final composite pass.
pub struct PostFinalPass {
    device: Device,
    library: ShaderLibrary,
    cache: PipelineCache<String, RenderPipeline>,
    layout: BindGroupLayout,
    uniform_buffer: Buffer,
    sampler: Sampler,
}

impl PostFinalPass {
    /// Creates and validates the post-final composite pass.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Shader`] if `post_final.wgsl` fails validation.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        library
            .update(SHADER_NAME, SHADER_BODY, context.shader_caps())
            .map_err(|e| RenderError::Shader {
                name: e.name().to_owned(),
                message: e.message().to_owned(),
            })?;

        let device = context.device().clone();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(SHADER_NAME),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            u64::try_from(std::mem::size_of::<PostFinalUniforms>()).unwrap_or(32),
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("post_final_uniforms"),
            size: u64::try_from(std::mem::size_of::<PostFinalUniforms>()).unwrap_or(32),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("post_final_linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });

        Ok(Self {
            device,
            library,
            cache: PipelineCache::new(),
            layout,
            uniform_buffer,
            sampler,
        })
    }

    fn pipeline(&mut self, format: TextureFormat) -> Result<&RenderPipeline, RenderError> {
        let source = self
            .library
            .get(SHADER_NAME)
            .ok_or_else(|| RenderError::MissingShader {
                name: SHADER_NAME.to_owned(),
            })?
            .source();
        let module = self.device.create_shader_module(ShaderModuleDescriptor {
            label: Some(SHADER_NAME),
            source,
        });
        let pl_layout = self
            .device
            .create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some(SHADER_NAME),
                bind_group_layouts: &[Some(&self.layout)],
                immediate_size: 0,
            });
        let key = format!("{format:?}");
        let inputs = Inputs::empty()
            .with_bytes(SHADER_BODY.as_bytes())
            .with_bytes(key.as_bytes());
        self.cache
            .get_or_build(key, inputs, || -> Result<RenderPipeline, RenderError> {
                Ok(self
                    .device
                    .create_render_pipeline(&RenderPipelineDescriptor {
                        label: Some(SHADER_NAME),
                        layout: Some(&pl_layout),
                        vertex: VertexState {
                            module: &module,
                            entry_point: Some("vs_main"),
                            compilation_options: PipelineCompilationOptions::default(),
                            buffers: &[],
                        },
                        fragment: Some(FragmentState {
                            module: &module,
                            entry_point: Some("fs_main"),
                            compilation_options: PipelineCompilationOptions::default(),
                            targets: &[Some(ColorTargetState {
                                format,
                                blend: None,
                                write_mask: ColorWrites::ALL,
                            })],
                        }),
                        primitive: PrimitiveState::default(),
                        depth_stencil: None,
                        multisample: MultisampleState::default(),
                        multiview_mask: None,
                        cache: None,
                    }))
            })
            .map_err(|f| RenderError::Pipeline {
                message: f.error.clone(),
            })
    }

    /// Records the post-final composite pass into `ctx.target`.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError`] if pipeline compilation fails.
    #[allow(clippy::cast_precision_loss)]
    pub fn record(
        &mut self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        ctx: &PostFinalRecordCtx<'_>,
    ) -> Result<(), RenderError> {
        let intensity = ctx.settings.effects_intensity.clamp(0.0, 1.0);
        let uniforms = PostFinalUniforms {
            glow_strength: ctx.settings.effective_glow(),
            vignette_strength: ctx.params.vignette_strength.max(0.0) * intensity,
            depth_fog_strength: ctx.params.depth_fog_strength.max(0.0) * intensity,
            crt_enabled: u32::from(ctx.settings.crt),
            time: ctx.time_secs,
            effects_intensity: intensity,
            resolution_px: [ctx.resolution_px.x as f32, ctx.resolution_px.y as f32],
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_final_bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(ctx.world_color),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(ctx.glow),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(ctx.depth),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let pipeline = self.pipeline(ctx.format)?;
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some(SHADER_NAME),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: ctx.target,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::BLACK),
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: ctx.timer.and_then(|t| t.writes(ctx.part)),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_final_uniforms_is_32_bytes() {
        assert_eq!(std::mem::size_of::<PostFinalUniforms>(), 32);
    }
}
