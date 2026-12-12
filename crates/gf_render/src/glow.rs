//! Offscreen HDR world target and bloom/glow mip-chain pass (`RenderPhase::Glow`).

use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use gf_core::glam::{IVec2, UVec2};
use gf_gpu::{FrameTimer, GpuContext, ShaderLibrary};
use gf_world::settings::GraphicsSettings;
use wgpu::{
    BindGroupLayout, BindingType, BlendComponent, BlendFactor, BlendOperation, BlendState, Buffer,
    BufferBindingType, BufferDescriptor, BufferUsages, Color, ColorTargetState, ColorWrites,
    CommandEncoder, Device, Extent3d, FilterMode, FragmentState, LoadOp, MipmapFilterMode,
    MultisampleState, Operations, PipelineCompilationOptions, PipelineLayoutDescriptor,
    PrimitiveState, Queue, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderModuleDescriptor, ShaderStages, StoreOp, Texture, TextureDescriptor, TextureDimension,
    TextureFormat, TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor,
    TextureViewDimension, VertexState,
};

use crate::error::RenderError;

/// HDR linear target format for world rendering and glow mip chains.
pub const WORLD_HDR_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// Number of mip levels in the glow pyramid.
const GLOW_MIPS: usize = 4;

const EXTRACT_SHADER: &str = "glow_extract";
const BLUR_SHADER: &str = "glow_blur";
const EXTRACT_BODY: &str = include_str!("shaders/glow_extract.wgsl");
const BLUR_BODY: &str = include_str!("shaders/glow_blur.wgsl");

/// Full WGSL source of `glow_extract.wgsl` (prepended with `Cell`).
#[must_use]
pub fn extract_shader_source() -> String {
    let mut s = gf_cellgrid::cell::gpu_cell_wgsl();
    s.push('\n');
    s.push_str(EXTRACT_BODY);
    s
}

/// Offscreen HDR `Rgba16Float` texture holding the linear-light world cells
/// and free-glyph particles prior to glow and post-processing.
pub struct WorldColorTarget {
    texture: Texture,
    view: TextureView,
    size: UVec2,
}

impl WorldColorTarget {
    /// Creates an offscreen HDR target of `size` physical pixels.
    #[must_use]
    pub fn new(device: &Device, size: UVec2) -> Self {
        let w = size.x.max(1);
        let h = size.y.max(1);
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("world_color"),
            size: Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: WORLD_HDR_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: Some(TextureViewDimension::D2),
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        Self {
            texture,
            view,
            size: UVec2::new(w, h),
        }
    }

    /// Texture view for rendering or sampling.
    #[must_use]
    pub const fn view(&self) -> &TextureView {
        &self.view
    }

    /// Underlying texture (for readback in tests).
    #[must_use]
    pub const fn texture(&self) -> &Texture {
        &self.texture
    }

    /// Dimensions in physical pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct GlowExtractUniforms {
    cell_px: [u32; 2],
    grid: [u32; 2],
    origin_px: [i32; 2],
    full_size_px: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct BlurUniforms {
    texel_size: [f32; 2],
    _pad: [f32; 2],
}

struct GlowMip {
    _texture: Texture,
    view: TextureView,
    size: UVec2,
}

/// Inputs required to record [`GlowPass`].
pub struct GlowRecordCtx<'a> {
    /// World cell buffer (`cells.world.fx` or `cells.world`).
    pub cells: &'a Buffer,
    /// Grid dimensions `(cols, rows)`.
    pub grid: UVec2,
    /// World cell size in physical pixels.
    pub cell_px: UVec2,
    /// World layer origin offset in pixels.
    pub origin_px: IVec2,
    /// Offscreen HDR world color view.
    pub world_color: &'a TextureView,
    /// G-buffer emissive view.
    pub emissive: &'a TextureView,
    /// Full physical viewport size.
    pub full_size_px: UVec2,
    /// Current presentation settings.
    pub settings: &'a GraphicsSettings,
    /// Optional GPU frame timer.
    pub timer: Option<&'a FrameTimer>,
    /// Profiler part index.
    pub part: u32,
}

/// Multi-level `Rgba16Float` bloom pass driven by `CellFlags::GLOW` and `gbuffer.emissive`.
pub struct GlowPass {
    device: Device,
    extract_layout: BindGroupLayout,
    extract_pipeline: RenderPipeline,
    extract_uniforms: Buffer,
    blur_layout: BindGroupLayout,
    downsample_pipeline: RenderPipeline,
    upsample_pipeline: RenderPipeline,
    blur_uniforms: Vec<Buffer>,
    sampler: Sampler,
    mips: Vec<GlowMip>,
    mip_base_size: UVec2,
    _dummy_black: Texture,
    dummy_black_view: TextureView,
}

impl GlowPass {
    /// Creates and validates the glow extract and blur pipelines.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Shader`] if either WGSL shader fails `naga` validation.
    #[allow(clippy::too_many_lines)]
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        let extract_src = extract_shader_source();
        library
            .update(EXTRACT_SHADER, &extract_src, context.shader_caps())
            .map_err(|e| RenderError::Shader {
                name: e.name().to_owned(),
                message: e.message().to_owned(),
            })?;
        library
            .update(BLUR_SHADER, BLUR_BODY, context.shader_caps())
            .map_err(|e| RenderError::Shader {
                name: e.name().to_owned(),
                message: e.message().to_owned(),
            })?;

        let device = context.device().clone();
        let cell_size = u64::try_from(std::mem::size_of::<gf_cellgrid::GpuCell>()).unwrap_or(16);

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("glow_linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            ..Default::default()
        });

        let extract_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(EXTRACT_SHADER),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            u64::try_from(std::mem::size_of::<GlowExtractUniforms>()).unwrap_or(32),
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(cell_size),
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
                        sample_type: TextureSampleType::Float { filterable: true },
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

        let extract_mod = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(EXTRACT_SHADER),
            source: library
                .get(EXTRACT_SHADER)
                .ok_or_else(|| RenderError::MissingShader {
                    name: EXTRACT_SHADER.to_owned(),
                })?
                .source(),
        });
        let extract_pl_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some(EXTRACT_SHADER),
            bind_group_layouts: &[Some(&extract_layout)],
            immediate_size: 0,
        });
        let extract_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some(EXTRACT_SHADER),
            layout: Some(&extract_pl_layout),
            vertex: VertexState {
                module: &extract_mod,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &extract_mod,
                entry_point: Some("fs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: WORLD_HDR_FORMAT,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let blur_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(BLUR_SHADER),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            u64::try_from(std::mem::size_of::<BlurUniforms>()).unwrap_or(16),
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
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let blur_mod = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(BLUR_SHADER),
            source: library
                .get(BLUR_SHADER)
                .ok_or_else(|| RenderError::MissingShader {
                    name: BLUR_SHADER.to_owned(),
                })?
                .source(),
        });
        let blur_pl_layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some(BLUR_SHADER),
            bind_group_layouts: &[Some(&blur_layout)],
            immediate_size: 0,
        });
        let downsample_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("glow_downsample"),
            layout: Some(&blur_pl_layout),
            vertex: VertexState {
                module: &blur_mod,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &blur_mod,
                entry_point: Some("fs_downsample"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: WORLD_HDR_FORMAT,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let additive = BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        };
        let upsample_pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("glow_upsample"),
            layout: Some(&blur_pl_layout),
            vertex: VertexState {
                module: &blur_mod,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &blur_mod,
                entry_point: Some("fs_upsample"),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &[Some(ColorTargetState {
                    format: WORLD_HDR_FORMAT,
                    blend: Some(additive),
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let extract_uniforms = device.create_buffer(&BufferDescriptor {
            label: Some("glow_extract_uniforms"),
            size: u64::try_from(std::mem::size_of::<GlowExtractUniforms>()).unwrap_or(32),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut blur_uniforms = Vec::with_capacity(GLOW_MIPS * 2);
        for i in 0..(GLOW_MIPS * 2) {
            blur_uniforms.push(device.create_buffer(&BufferDescriptor {
                label: Some(&format!("glow_blur_u_{i}")),
                size: u64::try_from(std::mem::size_of::<BlurUniforms>()).unwrap_or(16),
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }

        let dummy_black = device.create_texture(&TextureDescriptor {
            label: Some("glow_dummy_black"),
            size: Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: WORLD_HDR_FORMAT,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: Some(TextureViewDimension::D2),
        });
        let dummy_black_view = dummy_black.create_view(&TextureViewDescriptor::default());

        Ok(Self {
            device,
            extract_layout,
            extract_pipeline,
            extract_uniforms,
            blur_layout,
            downsample_pipeline,
            upsample_pipeline,
            blur_uniforms,
            sampler,
            mips: Vec::new(),
            mip_base_size: UVec2::ZERO,
            _dummy_black: dummy_black,
            dummy_black_view,
        })
    }

    fn ensure_mips(&mut self, full_size: UVec2) {
        let base = UVec2::new((full_size.x / 2).max(1), (full_size.y / 2).max(1));
        if self.mip_base_size == base && self.mips.len() == GLOW_MIPS {
            return;
        }
        self.mips.clear();
        let mut size = base;
        for level in 0..GLOW_MIPS {
            let texture = self.device.create_texture(&TextureDescriptor {
                label: Some(&format!("glow_mip_{level}")),
                size: Extent3d {
                    width: size.x,
                    height: size.y,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format: WORLD_HDR_FORMAT,
                usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
                texture_binding_view_dimension: Some(TextureViewDimension::D2),
            });
            let view = texture.create_view(&TextureViewDescriptor::default());
            self.mips.push(GlowMip {
                _texture: texture,
                view,
                size,
            });
            size = UVec2::new((size.x / 2).max(1), (size.y / 2).max(1));
        }
        self.mip_base_size = base;
    }

    /// Records the glow extract and blur passes, returning the resulting glow
    /// texture view (or a 1x1 black dummy view when glow is disabled).
    #[allow(clippy::cast_precision_loss, clippy::too_many_lines)]
    pub fn record(
        &mut self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        ctx: &GlowRecordCtx<'_>,
    ) -> &TextureView {
        if ctx.settings.effective_glow() <= 1e-4
            || ctx.full_size_px.x == 0
            || ctx.full_size_px.y == 0
        {
            return &self.dummy_black_view;
        }

        self.ensure_mips(ctx.full_size_px);

        let extract_u = GlowExtractUniforms {
            cell_px: [ctx.cell_px.x, ctx.cell_px.y],
            grid: [ctx.grid.x, ctx.grid.y],
            origin_px: [ctx.origin_px.x, ctx.origin_px.y],
            full_size_px: [ctx.full_size_px.x, ctx.full_size_px.y],
        };
        queue.write_buffer(&self.extract_uniforms, 0, bytemuck::bytes_of(&extract_u));

        let extract_bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glow_extract_bg"),
            layout: &self.extract_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.extract_uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: ctx.cells.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(ctx.world_color),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(ctx.emissive),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(EXTRACT_SHADER),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &self.mips[0].view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: ctx.timer.and_then(|t| t.writes(ctx.part)),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.extract_pipeline);
            pass.set_bind_group(0, &extract_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // Downsample 0 -> 1 -> 2 -> 3
        for level in 0..(GLOW_MIPS - 1) {
            let src_size = self.mips[level].size;
            let u = BlurUniforms {
                texel_size: [1.0 / src_size.x as f32, 1.0 / src_size.y as f32],
                _pad: [0.0, 0.0],
            };
            queue.write_buffer(&self.blur_uniforms[level], 0, bytemuck::bytes_of(&u));
            let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("glow_down_bg"),
                layout: &self.blur_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.blur_uniforms[level].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.mips[level].view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("glow_downsample"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &self.mips[level + 1].view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Clear(Color::TRANSPARENT),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.downsample_pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // Additive upsample 3 -> 2 -> 1 -> 0
        for level in (0..(GLOW_MIPS - 1)).rev() {
            let src_size = self.mips[level + 1].size;
            let u_idx = GLOW_MIPS + level;
            let u = BlurUniforms {
                texel_size: [1.0 / src_size.x as f32, 1.0 / src_size.y as f32],
                _pad: [0.0, 0.0],
            };
            queue.write_buffer(&self.blur_uniforms[u_idx], 0, bytemuck::bytes_of(&u));
            let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("glow_up_bg"),
                layout: &self.blur_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.blur_uniforms[u_idx].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.mips[level + 1].view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some("glow_upsample"),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: &self.mips[level].view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: Operations {
                        load: LoadOp::Load,
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.upsample_pipeline);
            pass.set_bind_group(0, &bg, &[]);
            pass.draw(0..3, 0..1);
        }

        &self.mips[0].view
    }
}
