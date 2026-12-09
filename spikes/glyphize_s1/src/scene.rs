//! The scene pass: the G-buffer of the spike.
//!
//! The scene is a small 2.5D world, written out by a shader into the five
//! G-buffer targets of architecture.md 8.3, so that the glyphize pass has
//! the same inputs it will have in the engine.
//!
//! This is throwaway code. The scene pass of the engine arrives in
//! milestone 3, with the tile layers, the painted layers and the sprites.

use bytemuck::{Pod, Zeroable};
use gf_core::glam::UVec2;
use gf_gpu::GpuContext;
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingType, Buffer, BufferBindingType, BufferDescriptor, BufferUsages,
    ColorTargetState, ColorWrites, CommandEncoder, Device, FragmentState, MultisampleState,
    PipelineCompilationOptions, PrimitiveState, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipeline, RenderPipelineDescriptor, ShaderModuleDescriptor, ShaderStages, Texture,
    TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
    TextureView, TextureViewDescriptor, VertexState,
};

/// The colour of the world.
pub const ALBEDO_FORMAT: TextureFormat = TextureFormat::Rgba8UnormSrgb;

/// How far away the world is.
pub const DEPTH_FORMAT: TextureFormat = TextureFormat::R32Float;

/// The material of the world.
pub const MATERIAL_FORMAT: TextureFormat = TextureFormat::R16Uint;

/// What glows.
pub const EMISSIVE_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// The format of the normal of the world.
///
/// The question of architecture.md 8.3 is which of the two the engine
/// takes: three numbers of eight bits each, or two numbers of sixteen
/// bits with the normal folded into them. The spike renders both.
#[must_use]
pub const fn normal_format(octahedral: bool) -> TextureFormat {
    if octahedral {
        TextureFormat::Rg16Float
    } else {
        TextureFormat::Rgba8Unorm
    }
}

/// The shader of the scene.
const SCENE_SHADER: &str = include_str!("shaders/scene.wgsl");

/// The camera of the scene, as the shader sees it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Camera {
    /// Where the camera looks, in design units.
    offset: [f32; 2],
    /// The size of the picture, in pixels.
    size: [f32; 2],
    /// The time, for the water.
    time: f32,
    /// How many bits the normal is written with.
    normal_bits: u32,
}

/// The pass that draws the scene into the G-buffer.
pub struct ScenePass {
    pipeline: RenderPipeline,
    bind_group: BindGroup,
    camera_buffer: Buffer,
    views: [TextureView; 5],
    size: UVec2,
}

impl ScenePass {
    /// Creates the pass and the G-buffer.
    ///
    /// The normal of the G-buffer is either three numbers of eight bits
    /// or two numbers of sixteen bits with the normal folded into them,
    /// and the shader that draws the world is the one that matches.
    ///
    /// # Panics
    ///
    /// Panics when the shader does not compile, which is a mistake in the
    /// spike and not something that can happen at runtime.
    #[must_use]
    pub fn new(context: &GpuContext, size: UVec2, octahedral: bool) -> Self {
        let device = context.device();

        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("scene"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some("scene"),
            source: wgpu::ShaderSource::Wgsl(SCENE_SHADER.into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("scene"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("scene"),
            layout: Some(&pipeline_layout),
            vertex: VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &module,
                entry_point: Some(if octahedral {
                    "fs_main_packed"
                } else {
                    "fs_main"
                }),
                compilation_options: PipelineCompilationOptions::default(),
                targets: &targets(octahedral),
            }),
            primitive: PrimitiveState::default(),
            depth_stencil: None,
            multisample: MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let camera = Camera {
            offset: [0.0, 0.0],
            size: [as_f32(size.x), as_f32(size.y)],
            time: 0.0,
            normal_bits: 8,
        };
        let camera_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("camera"),
            size: std::mem::size_of::<Camera>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        context
            .queue()
            .write_buffer(&camera_buffer, 0, bytemuck::bytes_of(&camera));

        let textures = [
            make_texture(device, ALBEDO_FORMAT, size, "gbuffer.albedo"),
            make_texture(device, normal_format(octahedral), size, "gbuffer.normal"),
            make_texture(device, DEPTH_FORMAT, size, "gbuffer.depth"),
            make_texture(device, MATERIAL_FORMAT, size, "gbuffer.material"),
            make_texture(device, EMISSIVE_FORMAT, size, "gbuffer.emissive"),
        ];
        let views: Vec<TextureView> = textures
            .iter()
            .map(|texture| texture.create_view(&TextureViewDescriptor::default()))
            .collect();

        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("scene"),
            layout: &layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        Self {
            pipeline,
            bind_group,
            camera_buffer,
            views: [
                views[0].clone(),
                views[1].clone(),
                views[2].clone(),
                views[3].clone(),
                views[4].clone(),
            ],
            size,
        }
    }

    /// The view of the colour of the world.
    #[must_use]
    pub const fn albedo_view(&self) -> &TextureView {
        &self.views[0]
    }

    /// The view of the material of the world.
    #[must_use]
    pub const fn material_view(&self) -> &TextureView {
        &self.views[3]
    }

    /// The view of the normal of the world.
    #[must_use]
    pub const fn normal_view(&self) -> &TextureView {
        &self.views[1]
    }

    /// The view of what glows.
    #[must_use]
    pub const fn emissive_view(&self) -> &TextureView {
        &self.views[4]
    }

    /// The view of the depth of the world.
    #[must_use]
    pub const fn depth_view(&self) -> &TextureView {
        &self.views[2]
    }

    /// Moves the camera, and sets the time of the scene.
    pub fn set_camera(&self, queue: &wgpu::Queue, offset: [f32; 2], time: f32, normal_bits: u32) {
        let camera = Camera {
            offset,
            size: [as_f32(self.size.x), as_f32(self.size.y)],
            time,
            normal_bits,
        };
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
    }

    /// Draws the scene into the G-buffer.
    ///
    /// The timer measures the pass, when there is one.
    pub fn draw(&self, encoder: &mut CommandEncoder, timer: Option<&gf_gpu::FrameTimer>) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("scene"),
            color_attachments: &[
                Some(RenderPassColorAttachment {
                    view: &self.views[0],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(RenderPassColorAttachment {
                    view: &self.views[1],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(RenderPassColorAttachment {
                    view: &self.views[2],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(RenderPassColorAttachment {
                    view: &self.views[3],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
                Some(RenderPassColorAttachment {
                    view: &self.views[4],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                }),
            ],
            depth_stencil_attachment: None,
            timestamp_writes: timer.and_then(|timer| timer.writes(0)),
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        // One oversized triangle: three vertices cover the picture.
        pass.draw(0..3, 0..1);
    }
}

/// The targets of the G-buffer, in the order of the attachments.
fn targets(octahedral: bool) -> [Option<ColorTargetState>; 5] {
    [
        ALBEDO_FORMAT,
        normal_format(octahedral),
        DEPTH_FORMAT,
        MATERIAL_FORMAT,
        EMISSIVE_FORMAT,
    ]
    .map(|format| {
        Some(ColorTargetState {
            format,
            blend: None,
            write_mask: ColorWrites::ALL,
        })
    })
}

/// A size as a float, without losing anything that matters.
fn as_f32(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

/// Makes one target of the G-buffer.
fn make_texture(device: &Device, format: TextureFormat, size: UVec2, label: &str) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.x,
            height: size.y,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
    })
}

/// The sample type of the colour of the world.
pub const ALBEDO_SAMPLE: TextureSampleType = TextureSampleType::Float { filterable: true };

/// The sample type of the material of the world.
pub const MATERIAL_SAMPLE: TextureSampleType = TextureSampleType::Uint;
