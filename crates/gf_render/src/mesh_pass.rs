//! The mesh pass: the fixed-angle models of the world drawn into the
//! G-buffer, with depth testing against the tiles and the painted layers
//! (ADR 0009, docs/architecture.md 7.3, 8.3).
//!
//! The scene pass draws the tiles, the sprites and the painted layers in
//! the painter's order, and the G-buffer's depth is a colour target that
//! nothing tests against. A model sorts against them by the **same**
//! value they write — the sort key of the projection, `dy·depth_a +
//! dz·depth_b`, larger is farther — so the pass works in three steps:
//!
//! 1. the scene pass writes the six targets of the G-buffer, as it always
//!    has, and the painter's order is still the only depth there is;
//! 2. the **depth seed** remaps that depth into a hardware attachment, the
//!    one number both sides agree on being the sort key over the far
//!    plane;
//! 3. the **meshes** draw into the six targets, which are loaded and not
//!    cleared (a clear would wipe the baked shadow of the painted
//!    layers), against the seeded attachment.
//!
//! The seed is its own pass because it *reads* the G-buffer's depth while
//! the mesh pass *writes* it: the same texture cannot be both a sampled
//! binding and a writable attachment in one pass.
//!
//! The one number the sort depends on is the **far plane**, and it is one
//! uniform that both passes read. A pixel that nothing drew holds a key of
//! zero, which is the camera plane and the same value as a surface standing
//! exactly at the camera, so the seed sends a pixel that nothing drew to
//! the far end of the depth and the alpha of the albedo is what tells the
//! two apart. A depth that is negative — a surface above the camera at the
//! camera's own ground line, which the oblique projection shows — is nearer
//! than everything, and clamps to the near end on both sides.
//!
//! The vertex stage projects with the constants of `Projection25` and the
//! map of `scene.wgsl`, so a model lands where the world is, and it
//! carries the sort key of the corner down to the fragment stage, which
//! writes it to the depth target the lighting and the glyphize read.
//!
//! A model whose mesh is not loaded is not drawn, with one warning for it
//! (the pattern of the tilesets and the sheets). A mesh that does not
//! validate is the placeholder cube of the loader, which is the fail-soft
//! rule of the engine (docs/architecture.md 1.4, 1.5).

use std::num::NonZeroU64;

use gf_core::glam::UVec2;
use gf_gpu::{GpuContext, Inputs, PipelineCache, ShaderLibrary};
use wgpu::{
    BindGroup, BindGroupLayout, BindingType, Buffer, BufferBindingType, BufferUsages,
    ColorTargetState, CompareFunction, DepthStencilState, Device, FragmentState, IndexFormat,
    LoadOp, MultisampleState, PipelineCompilationOptions, PrimitiveState,
    RenderPassColorAttachment, RenderPassDepthStencilAttachment, RenderPassDescriptor,
    RenderPipeline, RenderPipelineDescriptor, ShaderModuleDescriptor, ShaderStages, StoreOp,
    VertexAttribute, VertexBufferLayout, VertexFormat, VertexState, VertexStepMode,
};

use crate::error::RenderError;
use crate::extract::{ExtractedCamera, ExtractedMesh};
use crate::gbuffer::{DepthBuffer, GBuffer, GBufferTarget, HARDWARE_DEPTH_FORMAT};
use crate::mesh::{MESH_VERTEX_SIZE, MeshBuffers, MeshRange};

/// The name the mesh shader is known by.
pub const MESH_SHADER_NAME: &str = "mesh";

/// The name the depth-seed shader is known by.
pub const SEED_SHADER_NAME: &str = "depth_seed";

/// The body of the mesh pass.
const MESH_BODY: &str = include_str!("shaders/mesh.wgsl");

/// The body of the depth seed.
const SEED_BODY: &str = include_str!("shaders/depth_seed.wgsl");

/// The size of the frame uniform, in bytes: the picture, the projection,
/// the camera, the far plane and the time.
pub const FRAME_UNIFORM_SIZE: u64 = 64;

/// The size of one instance, in bytes.
pub const INSTANCE_SIZE: u64 = 40;

/// The uniforms both passes of the model drawing read.
///
/// The depth seed reads the far plane of it and nothing else; the mesh
/// pass reads the map of the projection and the camera. They are one
/// buffer so that the two sides cannot disagree about the far plane,
/// which is the one number the sort depends on.
///
/// The layout is pinned by the tests, the way the layer uniforms are
/// (docs/architecture.md 8.4).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MeshFrameUniform {
    /// How many pixels the picture is, wide and tall.
    ///
    /// The two `vec2`s come first, so that both of them sit on an eight
    /// byte edge: a `vec2` of the shader is aligned to eight, and the
    /// layout of the two sides has to agree (docs/architecture.md 8.4).
    pub size: [f32; 2],
    /// Where the camera is on the ground, in units.
    pub camera: [f32; 2],
    /// How many pixels a unit of the world is, with the zoom of the
    /// camera in it.
    pub scale: f32,
    /// How much a step forward is on the screen, compared with a step to
    /// the right.
    pub k_depth: f32,
    /// How much a step up is on the screen.
    pub k_height: f32,
    /// How much a step forward counts in the sort key.
    pub depth_a: f32,
    /// How much a step up counts in the sort key.
    pub depth_b: f32,
    /// How high the camera is, in units.
    pub camera_height: f32,
    /// The far plane of the hardware depth, in the units of the sort key.
    pub far: f32,
    /// How long the world has been drawn, in seconds: the wiggle.
    pub time: f32,
    /// Padding, so that the uniform is a whole number of sixteen bytes.
    pub padding: [f32; 4],
}

impl MeshFrameUniform {
    /// The uniform of a frame: the picture, the camera, the far plane and
    /// the time.
    #[must_use]
    pub fn new(size: UVec2, camera: &ExtractedCamera, far: f32, time: f32) -> Self {
        let projection = camera.projection;
        Self {
            size: [as_f32(i64::from(size.x)), as_f32(i64::from(size.y))],
            camera: [
                as_f32(i64::from(camera.position.x)),
                as_f32(i64::from(camera.position.y)),
            ],
            scale: projection.scale(camera.zoom),
            k_depth: projection.k_depth,
            k_height: projection.k_height,
            depth_a: projection.depth_a,
            depth_b: projection.depth_b,
            camera_height: as_f32(i64::from(camera.height)),
            far,
            time,
            padding: [0.0; 4],
        }
    }
}

/// One model, as the vertex stage draws it.
///
/// The geometry of the model is the vertex buffer of [`MeshBuffers`]; this
/// is the place of it, the way it faces, and what it is drawn with. The
/// instance data is a vertex buffer of its own, one instance a draw, so
/// the draw names where the instance is and no two draws have to agree
/// about an index.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct MeshInstanceGpu {
    /// Where the model stands, in the units of the world.
    pub place: [f32; 2],
    /// How high it stands, in the units of the world.
    pub height: f32,
    /// Which way it faces: the yaw of the entity, in radians.
    pub yaw: f32,
    /// Which way it faces: its own pitch, in radians.
    pub pitch: f32,
    /// A colour multiplied over the colours of the corners, packed sRGB.
    pub tint: u32,
    /// How much the glow of the corners is scaled by.
    pub emissive_scale: f32,
    /// Which material the model is, as the G-buffer holds it.
    pub material: u32,
    /// How far the head-to-tail wiggle swings, in world units. Zero is a
    /// rigid model.
    pub wiggle: f32,
    /// Half the length of the model along its body, in world units: the
    /// envelope of the wiggle, which is one at the tail and zero at the
    /// head.
    pub body_half: f32,
}

impl MeshInstanceGpu {
    /// The instance of one model of the extract.
    ///
    /// The range of the mesh says where its geometry is and how long its
    /// body is; the extract says where it stands, which way it faces and
    /// what it is drawn with.
    #[must_use]
    pub fn new(mesh: &ExtractedMesh, range: MeshRange) -> Self {
        Self {
            place: [
                as_f32(i64::from(mesh.position.x)),
                as_f32(i64::from(mesh.position.y)),
            ],
            height: as_f32(i64::from(mesh.height)),
            yaw: mesh.orientation.yaw_radians(),
            pitch: mesh.orientation.pitch_radians(),
            tint: mesh.tint.pack(),
            emissive_scale: mesh.emissive_scale,
            material: mesh.material,
            wiggle: mesh.wiggle,
            body_half: range.body_half,
        }
    }
}

/// One model to draw: the instance, and where its geometry is in the
/// shared buffers.
///
/// The two are apart in the code because they come from apart in the
/// world: the place of the model is the extract's, and the geometry is
/// the mesh's, and a frame of models is a list of the two together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MeshDraw {
    /// Where the model stands, which way it faces, and what it is drawn
    /// with.
    pub instance: MeshInstanceGpu,
    /// Where its geometry is, and how long its body is.
    pub range: MeshRange,
}

/// The far plane of the hardware depth, in the units of the sort key.
///
/// The seed and the mesh pass have to agree on it, and it has to be past
/// everything the picture can show, or a model beyond it is clipped away
/// where the world is drawn. It is the sort key of the far edge of the
/// picture, with a margin: the ground of the top edge of the picture is
/// `height / scale / k_depth` units ahead of the camera, and its key is
/// that times `depth_a`. A projection with neither a depth nor a height
/// has no far plane worth naming, and a plain one is used.
#[must_use]
pub fn far_plane(projection: &gf_world::Projection25, size: UVec2, zoom: f32) -> f32 {
    let scale = f64::from(projection.scale(zoom));
    let k_depth = f64::from(projection.k_depth);
    if scale <= 0.0 || k_depth <= 1.0e-6 {
        return 64.0;
    }
    let ahead = f64::from(size.y) / scale / k_depth;
    let key = ahead * f64::from(projection.depth_a);
    if !key.is_finite() || key <= 0.0 {
        return 64.0;
    }
    narrow(key * 2.0)
}

/// The pass that draws the models of the world.
pub struct MeshPass {
    device: Device,
    library: ShaderLibrary,
    cache: PipelineCache<MeshKey, RenderPipeline>,
    seed_cache: PipelineCache<MeshKey, RenderPipeline>,
    frame_layout: BindGroupLayout,
    frame_bind_group: BindGroup,
    frame_uniforms: Buffer,
    depth_layout: BindGroupLayout,
    instances: Buffer,
    instance_capacity: u64,
}

impl MeshPass {
    /// Creates the pass and validates its shaders.
    ///
    /// # Errors
    ///
    /// Returns an error when a shader does not validate.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        for (name, body) in [(MESH_SHADER_NAME, MESH_BODY), (SEED_SHADER_NAME, SEED_BODY)] {
            library
                .update(name, body, context.shader_caps())
                .map_err(|error| RenderError::Shader {
                    name: error.name().to_owned(),
                    message: error.message().to_owned(),
                })?;
        }

        let device = context.device().clone();
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(MESH_SHADER_NAME),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX_FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(FRAME_UNIFORM_SIZE),
                },
                count: None,
            }],
        });
        let frame_uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh frame"),
            size: FRAME_UNIFORM_SIZE,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(MESH_SHADER_NAME),
            layout: &frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniforms.as_entire_binding(),
            }],
        });
        // The depth of the G-buffer, as the seed reads it: a whole float
        // a pixel, and the seed reads the pixel of the fragment, so it is
        // not filtered.
        let depth_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(SEED_SHADER_NAME),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let instances = Self::empty_instances(&device);

        Ok(Self {
            device,
            library,
            cache: PipelineCache::new(),
            seed_cache: PipelineCache::new(),
            frame_layout,
            frame_bind_group,
            frame_uniforms,
            depth_layout,
            instances,
            instance_capacity: 0,
        })
    }

    /// A buffer to hold the instances in, before the first one is
    /// uploaded.
    fn empty_instances(device: &Device) -> Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mesh instances"),
            size: INSTANCE_SIZE,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// The pipeline of the models, built when needed.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader is missing or the pipeline cannot
    /// be built.
    fn pipeline<'p>(
        device: &Device,
        library: &ShaderLibrary,
        frame_layout: &BindGroupLayout,
        cache: &'p mut PipelineCache<MeshKey, RenderPipeline>,
    ) -> Result<&'p RenderPipeline, RenderError> {
        let source = library
            .get(MESH_SHADER_NAME)
            .ok_or_else(|| RenderError::MissingShader {
                name: MESH_SHADER_NAME.to_owned(),
            })?
            .source();
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(MESH_SHADER_NAME),
            source,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(MESH_SHADER_NAME),
            bind_group_layouts: &[Some(frame_layout)],
            immediate_size: 0,
        });
        let key = MeshKey::for_mesh();
        let inputs = Inputs::empty()
            .with_bytes(MESH_BODY.as_bytes())
            .with_bytes(key.label.as_bytes());

        cache
            .get_or_build(key, inputs, || -> Result<RenderPipeline, RenderError> {
                Ok(device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(MESH_SHADER_NAME),
                    layout: Some(&pipeline_layout),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        compilation_options: PipelineCompilationOptions::default(),
                        buffers: &[Some(corner_layout()), Some(instance_layout())],
                    },
                    fragment: Some(FragmentState {
                        module: &module,
                        entry_point: Some("fs_main"),
                        compilation_options: PipelineCompilationOptions::default(),
                        targets: &crate::mesh_pass::gbuffer_targets(),
                    }),
                    primitive: PrimitiveState::default(),
                    depth_stencil: Some(DepthStencilState {
                        format: HARDWARE_DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                }))
            })
            .map_err(|failure| RenderError::Pipeline {
                message: failure.error.clone(),
            })
    }

    /// The pipeline of the seed, built when needed.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader is missing or the pipeline cannot
    /// be built.
    fn seed_pipeline<'p>(
        device: &Device,
        library: &ShaderLibrary,
        frame_layout: &BindGroupLayout,
        depth_layout: &BindGroupLayout,
        cache: &'p mut PipelineCache<MeshKey, RenderPipeline>,
    ) -> Result<&'p RenderPipeline, RenderError> {
        let source = library
            .get(SEED_SHADER_NAME)
            .ok_or_else(|| RenderError::MissingShader {
                name: SEED_SHADER_NAME.to_owned(),
            })?
            .source();
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(SEED_SHADER_NAME),
            source,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(SEED_SHADER_NAME),
            bind_group_layouts: &[Some(frame_layout), Some(depth_layout)],
            immediate_size: 0,
        });
        let key = MeshKey::for_seed();
        let inputs = Inputs::empty()
            .with_bytes(SEED_BODY.as_bytes())
            .with_bytes(key.label.as_bytes());

        cache
            .get_or_build(key, inputs, || -> Result<RenderPipeline, RenderError> {
                Ok(device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(SEED_SHADER_NAME),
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
                        targets: &[],
                    }),
                    primitive: PrimitiveState::default(),
                    depth_stencil: Some(DepthStencilState {
                        format: HARDWARE_DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(CompareFunction::Always),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                }))
            })
            .map_err(|failure| RenderError::Pipeline {
                message: failure.error.clone(),
            })
    }

    /// Draws the models of a frame: the depth seed, and then the models.
    ///
    /// The six targets of the G-buffer are **loaded** and not cleared:
    /// what the scene pass wrote is the world, and a model draws over the
    /// part of it it covers. The depth attachment is loaded too: the seed
    /// wrote it, and the models test against it.
    ///
    /// # Errors
    ///
    /// Returns an error when a pipeline cannot be built.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        context: &GpuContext,
        gbuffer: &GBuffer,
        depth: &DepthBuffer,
        buffers: &MeshBuffers,
        camera: &ExtractedCamera,
        draws: &[MeshDraw],
        time: f32,
    ) -> Result<(), RenderError> {
        let far = far_plane(&camera.projection, gbuffer.size(), camera.zoom);
        let uniform = MeshFrameUniform::new(gbuffer.size(), camera, far, time);
        context
            .queue()
            .write_buffer(&self.frame_uniforms, 0, bytemuck::bytes_of(&uniform));

        let pipeline = Self::pipeline(
            &self.device,
            &self.library,
            &self.frame_layout,
            &mut self.cache,
        )?;
        let seed_pipeline = Self::seed_pipeline(
            &self.device,
            &self.library,
            &self.frame_layout,
            &self.depth_layout,
            &mut self.seed_cache,
        )?;

        let instances: Vec<MeshInstanceGpu> = draws.iter().map(|draw| draw.instance).collect();
        Self::upload_instances(
            &self.device,
            &mut self.instances,
            &mut self.instance_capacity,
            context,
            &instances,
        );

        let depth_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(SEED_SHADER_NAME),
            layout: &self.depth_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        gbuffer.view(GBufferTarget::Depth),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        gbuffer.view(GBufferTarget::Albedo),
                    ),
                },
            ],
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(MESH_SHADER_NAME),
            });

        Self::record_seed(
            &mut encoder,
            depth,
            &depth_group,
            seed_pipeline,
            &self.frame_bind_group,
        );
        Self::record_models(
            &mut encoder,
            gbuffer,
            depth,
            buffers,
            draws,
            pipeline,
            &self.frame_bind_group,
            &self.instances,
        );

        context.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// Records the seed: one fullscreen draw, into the depth attachment
    /// only, and nothing else.
    ///
    /// The attachment is cleared and then written for every pixel of the
    /// picture, so the clear is only there so that the attachment has a
    /// value in it before the draw.
    fn record_seed(
        encoder: &mut wgpu::CommandEncoder,
        depth: &DepthBuffer,
        depth_group: &BindGroup,
        pipeline: &RenderPipeline,
        frame: &BindGroup,
    ) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some(SEED_SHADER_NAME),
            color_attachments: &[],
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: depth.view(),
                depth_ops: Some(wgpu::Operations {
                    load: LoadOp::Clear(0.0),
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, depth_group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Records the models: the six targets of the G-buffer loaded, and
    /// the depth tested.
    #[allow(clippy::too_many_arguments)]
    fn record_models(
        encoder: &mut wgpu::CommandEncoder,
        gbuffer: &GBuffer,
        depth: &DepthBuffer,
        buffers: &MeshBuffers,
        draws: &[MeshDraw],
        pipeline: &RenderPipeline,
        frame: &BindGroup,
        instances: &Buffer,
    ) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some(MESH_SHADER_NAME),
            color_attachments: &loaded_attachments(gbuffer),
            depth_stencil_attachment: Some(RenderPassDepthStencilAttachment {
                view: depth.view(),
                depth_ops: Some(wgpu::Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_vertex_buffer(0, buffers.vertices().slice(..));
        pass.set_index_buffer(buffers.indices().slice(..), IndexFormat::Uint32);
        for (index, draw) in draws.iter().enumerate() {
            let start = u64::try_from(index).unwrap_or(u64::MAX) * INSTANCE_SIZE;
            let end = start + INSTANCE_SIZE;
            pass.set_vertex_buffer(1, instances.slice(start..end));
            let first = draw.range.first_index;
            let last = first.saturating_add(draw.range.index_count);
            pass.draw_indexed(first..last, 0, 0..1);
        }
    }

    /// Makes room for the instances of a frame, and uploads them.
    ///
    /// The buffer grows and is not shrunk: a scene does not get smaller
    /// for long.
    fn upload_instances(
        device: &Device,
        instances: &mut Buffer,
        capacity: &mut u64,
        context: &GpuContext,
        frame: &[MeshInstanceGpu],
    ) {
        let wanted = u64::try_from(frame.len()).unwrap_or(u64::MAX) * INSTANCE_SIZE;
        if wanted > *capacity {
            let wanted_capacity = wanted.max(4096);
            *instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("mesh instances"),
                size: wanted_capacity,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            *capacity = wanted_capacity;
        }
        if !frame.is_empty() {
            context
                .queue()
                .write_buffer(instances, 0, bytemuck::cast_slice(frame));
        }
    }
}

/// The six targets of the G-buffer, as the models write them.
fn gbuffer_targets() -> [Option<ColorTargetState>; 6] {
    let target = |format| {
        Some(ColorTargetState {
            format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    [
        target(crate::gbuffer::ALBEDO_FORMAT),
        target(crate::gbuffer::NORMAL_FORMAT),
        target(crate::gbuffer::DEPTH_FORMAT),
        target(crate::gbuffer::MATERIAL_FORMAT),
        target(crate::gbuffer::EMISSIVE_FORMAT),
        target(crate::gbuffer::SHADOW_FORMAT),
    ]
}

/// The six targets of the G-buffer, as the models load them.
///
/// Loaded and not cleared: the scene pass wrote the world into them, and
/// the models draw over the part of it they cover. A clear would wipe the
/// baked shadow of the painted layers, and the sky of the picture.
fn loaded_attachments(gbuffer: &GBuffer) -> [Option<RenderPassColorAttachment<'_>>; 6] {
    let load = |target| {
        Some(RenderPassColorAttachment {
            view: gbuffer.view(target),
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: LoadOp::Load,
                store: StoreOp::Store,
            },
        })
    };
    [
        load(GBufferTarget::Albedo),
        load(GBufferTarget::Normal),
        load(GBufferTarget::Depth),
        load(GBufferTarget::Material),
        load(GBufferTarget::Emissive),
        load(GBufferTarget::Shadow),
    ]
}

/// The layout of the corners of a mesh, as the vertex stage reads them.
fn corner_layout() -> VertexBufferLayout<'static> {
    VertexBufferLayout {
        array_stride: MESH_VERTEX_SIZE,
        step_mode: VertexStepMode::Vertex,
        attributes: &[
            VertexAttribute {
                format: VertexFormat::Float32x3,
                offset: 0,
                shader_location: 0,
            },
            VertexAttribute {
                format: VertexFormat::Float32x3,
                offset: 12,
                shader_location: 1,
            },
            VertexAttribute {
                format: VertexFormat::Uint32,
                offset: 24,
                shader_location: 2,
            },
            VertexAttribute {
                format: VertexFormat::Float32,
                offset: 28,
                shader_location: 3,
            },
        ],
    }
}

/// The layout of the instance of a model, as the vertex stage reads it.
fn instance_layout() -> VertexBufferLayout<'static> {
    VertexBufferLayout {
        array_stride: INSTANCE_SIZE,
        step_mode: VertexStepMode::Instance,
        attributes: &[
            VertexAttribute {
                format: VertexFormat::Float32x2,
                offset: 0,
                shader_location: 4,
            },
            VertexAttribute {
                format: VertexFormat::Float32,
                offset: 8,
                shader_location: 5,
            },
            VertexAttribute {
                format: VertexFormat::Float32,
                offset: 12,
                shader_location: 6,
            },
            VertexAttribute {
                format: VertexFormat::Float32,
                offset: 16,
                shader_location: 7,
            },
            VertexAttribute {
                format: VertexFormat::Uint32,
                offset: 20,
                shader_location: 8,
            },
            VertexAttribute {
                format: VertexFormat::Float32,
                offset: 24,
                shader_location: 9,
            },
            VertexAttribute {
                format: VertexFormat::Uint32,
                offset: 28,
                shader_location: 10,
            },
            VertexAttribute {
                format: VertexFormat::Float32,
                offset: 32,
                shader_location: 11,
            },
            VertexAttribute {
                format: VertexFormat::Float32,
                offset: 36,
                shader_location: 12,
            },
        ],
    }
}

/// The key of the pipelines of the pass.
///
/// The pipelines depend on the formats of the G-buffer and on the depth
/// attachment, which do not change while a device lives, so the key is
/// the name of the pipeline and the formats are in the inputs.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MeshKey {
    /// What the key is for: the models, or the seed.
    label: String,
}

impl MeshKey {
    /// The key of the pipeline of the models.
    #[must_use]
    pub fn for_mesh() -> Self {
        Self {
            label: MESH_SHADER_NAME.to_owned(),
        }
    }

    /// The key of the pipeline of the seed.
    #[must_use]
    pub fn for_seed() -> Self {
        Self {
            label: SEED_SHADER_NAME.to_owned(),
        }
    }
}

/// A whole number, as the float of the picture.
fn as_f32(value: i64) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    {
        value as f32
    }
}

/// A float of the wider kind, as the float of the picture.
fn narrow(value: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    {
        value as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use gf_assets::AssetId;
    use gf_cellgrid::color::Rgba8;
    use gf_core::fixed::Vec2Fx;
    use gf_core::ids::SimId;
    use gf_world::{Orientation25, Projection25};

    /// A camera at the origin, at the ground, not zoomed.
    fn camera() -> ExtractedCamera {
        ExtractedCamera {
            position: Vec2Fx::ZERO,
            height: 0,
            zoom: 1.0,
            projection: Projection25::pitch_52(),
        }
    }

    /// A model of the extract, standing at a place.
    fn model(position: Vec2Fx, orientation: Orientation25) -> ExtractedMesh {
        ExtractedMesh {
            identity: SimId::new(1),
            position,
            height: 0,
            depth: 0.0,
            orientation,
            mesh: AssetId::nil(),
            material: 5,
            tint: Rgba8::WHITE,
            emissive_scale: 1.0,
            wiggle: 0.0,
        }
    }

    /// The range of a mesh one unit long.
    fn range() -> MeshRange {
        MeshRange {
            first_index: 0,
            index_count: 3,
            body_half: 0.5,
        }
    }

    #[test]
    fn the_frame_uniform_is_the_layout_the_shader_reads() {
        assert_eq!(FRAME_UNIFORM_SIZE, 64);
        assert_eq!(
            std::mem::size_of::<MeshFrameUniform>(),
            usize::try_from(FRAME_UNIFORM_SIZE).unwrap_or(0)
        );
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, size), 0);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, camera), 8);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, scale), 16);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, k_depth), 20);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, k_height), 24);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, depth_a), 28);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, depth_b), 32);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, camera_height), 36);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, far), 40);
        assert_eq!(std::mem::offset_of!(MeshFrameUniform, time), 44);
    }

    #[test]
    fn the_instance_of_a_model_is_the_layout_the_shader_reads() {
        assert_eq!(INSTANCE_SIZE, 40);
        assert_eq!(
            std::mem::size_of::<MeshInstanceGpu>(),
            usize::try_from(INSTANCE_SIZE).unwrap_or(0)
        );
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, place), 0);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, height), 8);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, yaw), 12);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, pitch), 16);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, tint), 20);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, emissive_scale), 24);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, material), 28);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, wiggle), 32);
        assert_eq!(std::mem::offset_of!(MeshInstanceGpu, body_half), 36);
    }

    #[test]
    fn the_frame_uniform_carries_the_map_of_the_projection() {
        let mut camera = camera();
        camera.position = Vec2Fx::new(256, 512);
        camera.height = 128;
        camera.zoom = 2.0;
        let uniform = MeshFrameUniform::new(UVec2::new(1280, 720), &camera, 96.0, 1.5);

        assert_eq!(uniform.size, [1280.0, 720.0]);
        assert_eq!(uniform.scale, 12.0, "the pixels per unit, with the zoom");
        assert_eq!(uniform.k_depth, Projection25::pitch_52().k_depth);
        assert_eq!(uniform.depth_a, Projection25::pitch_52().depth_a);
        assert_eq!(uniform.camera, [256.0, 512.0]);
        assert_eq!(uniform.camera_height, 128.0);
        assert_eq!(uniform.far, 96.0);
        assert_eq!(uniform.time, 1.5);
    }

    #[test]
    fn the_far_plane_is_past_the_picture() {
        // The far plane has to be past everything the picture can show, or
        // a model beyond it is clipped where the world is drawn: the
        // ground of the top edge of the picture is the depth of the
        // picture, and the far plane is twice that.
        for (projection, zoom) in [
            (Projection25::pitch_52(), 1.0),
            (Projection25::oblique(), 1.0),
            (Projection25::oblique(), 4.0),
            (Projection25::isometric_like(), 0.5),
        ] {
            let far = far_plane(&projection, UVec2::new(1280, 720), zoom);
            assert!(far.is_finite(), "the far plane is a number");
            assert!(far > 0.0, "the far plane is past the camera");

            let scale = projection.scale(zoom);
            let ahead = 720.0 / scale / projection.k_depth;
            let key = ahead * projection.depth_a;
            assert!(
                far > key,
                "the far plane {far} is past the depth of the picture {key}"
            );
        }
    }

    #[test]
    fn a_projection_with_no_vertical_information_has_a_plain_far_plane() {
        // A projection with no depth on the screen cannot say how far the
        // picture reaches, and the pass falls back to a plain value
        // rather than a far plane of no distance.
        let flat = Projection25 {
            pixels_per_unit: 6.0,
            k_depth: 0.0,
            k_height: 1.0,
            depth_a: 1.0,
            depth_b: 0.25,
        };

        assert_eq!(far_plane(&flat, UVec2::new(1280, 720), 1.0), 64.0);
    }

    #[test]
    fn a_model_is_drawn_from_where_it_stands() {
        let mesh = model(
            Vec2Fx::new(256, 512),
            Orientation25::from_degrees(90.0, 0.0),
        );
        let instance = MeshInstanceGpu::new(&mesh, range());

        assert_eq!(instance.place, [256.0, 512.0]);
        assert_eq!(instance.height, 0.0);
        assert!((instance.yaw - std::f32::consts::FRAC_PI_2).abs() < 1.0e-3);
        assert_eq!(instance.pitch, 0.0);
        assert_eq!(instance.material, 5);
        assert_eq!(instance.body_half, 0.5);
    }

    #[test]
    fn a_model_of_no_wiggle_is_rigid() {
        let instance =
            MeshInstanceGpu::new(&model(Vec2Fx::ZERO, Orientation25::default()), range());

        assert_eq!(instance.wiggle, 0.0);
        assert_eq!(instance.emissive_scale, 1.0);
    }

    #[test]
    fn the_corners_of_a_mesh_are_the_layout_the_shader_reads() {
        let layout = corner_layout();
        assert_eq!(layout.array_stride, MESH_VERTEX_SIZE);
        assert_eq!(layout.step_mode, VertexStepMode::Vertex);
        let at = |location| {
            layout
                .attributes
                .iter()
                .find(|attribute| attribute.shader_location == location)
                .copied()
                .expect("the attribute is there")
        };
        assert_eq!(at(0).offset, 0);
        assert_eq!(at(0).format, VertexFormat::Float32x3);
        assert_eq!(at(1).offset, 12);
        assert_eq!(at(2).offset, 24);
        assert_eq!(at(3).offset, 28);
    }

    #[test]
    fn the_instance_of_a_model_is_a_vertex_buffer_of_its_own() {
        let layout = instance_layout();
        assert_eq!(layout.array_stride, INSTANCE_SIZE);
        assert_eq!(layout.step_mode, VertexStepMode::Instance);
        let locations: Vec<u32> = layout
            .attributes
            .iter()
            .map(|attribute| attribute.shader_location)
            .collect();
        assert_eq!(locations, vec![4, 5, 6, 7, 8, 9, 10, 11, 12]);
    }

    #[test]
    fn the_models_and_the_seed_are_two_pipelines() {
        assert_ne!(MeshKey::for_mesh(), MeshKey::for_seed());
    }
}

#[cfg(test)]
mod shader_tests {
    use super::*;
    use gf_gpu::shader::validate;

    /// The capabilities of a device that can do everything, so that the
    /// tests are about the shader and not about the hardware (the pattern
    /// of the shader tests of `gf_gpu`).
    fn caps() -> gf_gpu::ShaderCaps {
        gf_gpu::ShaderCaps::new(wgpu::Features::all(), wgpu::DownlevelFlags::all())
    }

    #[test]
    fn the_mesh_shader_validates_without_a_device() {
        // The validation is naga's own, so a mistake in the shader is
        // found by a test that needs no GPU: the same validator the GPU
        // library uses (docs/architecture.md 8.9).
        validate(MESH_SHADER_NAME, MESH_BODY, caps()).expect("the mesh shader is valid");
    }

    #[test]
    fn the_depth_seed_shader_validates_without_a_device() {
        validate(SEED_SHADER_NAME, SEED_BODY, caps()).expect("the seed shader is valid");
    }

    #[test]
    fn the_seed_and_the_model_divide_the_key_by_the_same_far_plane() {
        // The one number the sort depends on: the seed divides the key by
        // it, and the mesh vertex stage divides the key by it, so the two
        // shaders have to agree on the uniform. Both are the same struct
        // in the source, and this holds them to it.
        assert!(SEED_BODY.contains("key / frame.far"));
        assert!(MESH_BODY.contains("clamp(key / frame.far, 0.0, 1.0)"));
    }

    #[test]
    fn the_seed_sends_a_pixel_that_nothing_drew_to_the_far_end() {
        // The depth of a pixel that nothing drew is zero, which is the
        // camera plane, the same value as a surface that stands exactly
        // at the camera: the alpha of the colour is what tells them apart,
        // and a pixel that nothing drew is the far end of the depth.
        assert!(SEED_BODY.contains("gbuffer_albedo"));
        assert!(SEED_BODY.contains("select(1.0, key / frame.far, drawn)"));
    }
}
