//! The shading pass of the spike: the G-buffer is lit here.
//!
//! The scene pass writes what the world is made of, and this pass turns
//! that into the light of the world (architecture.md 8.3, 8.9). The
//! normal comes back out of the G-buffer before it is used, so this pass
//! is also where the packing of a normal shows its cost.

use bytemuck::{Pod, Zeroable};
use gf_core::glam::UVec2;
use gf_gpu::GpuContext;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayout, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, Buffer, BufferBindingType,
    BufferDescriptor, BufferUsages, ColorTargetState, ColorWrites, CommandEncoder, Device,
    FragmentState, MultisampleState, PipelineCompilationOptions, PrimitiveState,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    ShaderModuleDescriptor, ShaderStages, TextureDescriptor, TextureDimension, TextureFormat,
    TextureSampleType, TextureUsages, TextureView, TextureViewDescriptor, VertexState,
};

/// The light of the world.
pub const LIT_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// The shader of the shading.
const SHADE_SHADER: &str = include_str!("shaders/shade.wgsl");

/// The shader of the picture of the world.
const PICTURE_SHADER: &str = include_str!("shaders/shade_picture.wgsl");

/// The settings of the shading, as the shader sees them.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Shade {
    /// Whether the normal is packed octahedrally.
    octahedral: u32,
    _padding0: u32,
    _padding1: u32,
    _padding2: u32,
    /// The direction of the sun.
    sun: [f32; 3],
    /// How much of the sky reaches everything.
    ambient: f32,
}

/// The pass that lights the G-buffer.
pub struct ShadePass {
    pipeline: RenderPipeline,
    picture_pipeline: RenderPipeline,
    bind_group: BindGroup,
    picture_bind_group: BindGroup,
    lit: TextureView,
}

impl ShadePass {
    /// Creates the pass and the texture of the light.
    ///
    /// # Panics
    ///
    /// Panics when the shader does not compile, which is a mistake in the
    /// spike and not something that can happen at runtime.
    #[must_use]
    pub fn new(
        context: &GpuContext,
        size: UVec2,
        albedo: &TextureView,
        normal: &TextureView,
        emissive: &TextureView,
        octahedral: bool,
    ) -> Self {
        let device = context.device();
        let layout = bind_group_layout(device);
        let pipeline = pipeline(device, &layout);
        let settings_buffer = settings_buffer(device, context, octahedral);
        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("shade"),
            layout: &layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: settings_buffer.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(albedo),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(normal),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: BindingResource::TextureView(emissive),
                },
            ],
        });

        let lit = device.create_texture(&TextureDescriptor {
            label: Some("lit"),
            size: wgpu::Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: LIT_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let lit = lit.create_view(&TextureViewDescriptor::default());

        // The picture of the world before the glyphize: the banding of
        // a normal is in here, and nowhere else.
        let picture_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("shade picture"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let picture_pipeline = picture_pipeline(device, &picture_layout);
        let picture_bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("shade picture"),
            layout: &picture_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: BindingResource::TextureView(&lit),
            }],
        });

        Self {
            pipeline,
            picture_pipeline,
            bind_group,
            picture_bind_group,
            lit,
        }
    }

    /// The view of the light of the world.
    #[must_use]
    pub const fn lit_view(&self) -> &TextureView {
        &self.lit
    }

    /// Lights the G-buffer.
    ///
    /// The timer measures the pass, when there is one.
    pub fn draw(&self, encoder: &mut CommandEncoder, timer: Option<&gf_gpu::FrameTimer>) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("shade"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &self.lit,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: timer.and_then(|timer| timer.writes(1)),
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        // One oversized triangle: three vertices cover the picture.
        pass.draw(0..3, 0..1);
    }

    /// Draws the light of the world into a picture.
    ///
    /// The target is eight bits of sRGB, and the picture is the world
    /// before the glyphize has had its say in it.
    pub fn draw_picture(&self, encoder: &mut CommandEncoder, target: &TextureView) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("shade picture"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(&self.picture_pipeline);
        pass.set_bind_group(0, &self.picture_bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// The layout of the bindings of the pass.
fn bind_group_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("shade"),
        entries: &[
            BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            BindGroupLayoutEntry {
                binding: 1,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            BindGroupLayoutEntry {
                binding: 2,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            BindGroupLayoutEntry {
                binding: 3,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    })
}

/// The pipeline of the pass.
fn pipeline(device: &Device, layout: &BindGroupLayout) -> RenderPipeline {
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("shade"),
        source: wgpu::ShaderSource::Wgsl(SHADE_SHADER.into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("shade"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some("shade"),
        layout: Some(&pipeline_layout),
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
                format: LIT_FORMAT,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
        }),
        primitive: PrimitiveState::default(),
        depth_stencil: None,
        multisample: MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// The pipeline of the picture of the world.
fn picture_pipeline(device: &Device, layout: &BindGroupLayout) -> RenderPipeline {
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: Some("shade picture"),
        source: wgpu::ShaderSource::Wgsl(PICTURE_SHADER.into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("shade picture"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some("shade picture"),
        layout: Some(&pipeline_layout),
        vertex: VertexState {
            module: &module,
            entry_point: Some("vs_picture"),
            compilation_options: PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(FragmentState {
            module: &module,
            entry_point: Some("fs_picture"),
            compilation_options: PipelineCompilationOptions::default(),
            targets: &[Some(ColorTargetState {
                format: TextureFormat::Rgba8UnormSrgb,
                blend: None,
                write_mask: ColorWrites::ALL,
            })],
        }),
        primitive: PrimitiveState::default(),
        depth_stencil: None,
        multisample: MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

/// The settings of the shading, on the GPU.
fn settings_buffer(device: &Device, context: &GpuContext, octahedral: bool) -> Buffer {
    let settings = Shade {
        octahedral: u32::from(octahedral),
        _padding0: 0,
        _padding1: 0,
        _padding2: 0,
        // The sun of the spike, high and to the left.
        sun: [-0.398, 0.697, 0.597],
        ambient: 0.28,
    };
    let buffer = device.create_buffer(&BufferDescriptor {
        label: Some("shade settings"),
        size: std::mem::size_of::<Shade>() as u64,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    context
        .queue()
        .write_buffer(&buffer, 0, bytemuck::bytes_of(&settings));
    buffer
}
