//! In-tree `wgpu 31.0.1` renderer for `egui 0.38.0` (Spike S5, ADR 0007).
//!
//! Renders `egui::ClippedPrimitive` meshes directly onto an engine-owned
//! `wgpu::Device`/`Queue` without pulling `egui-wgpu` or downgrading `wgpu`.
//! Engine offscreen views (`gf_render::Offscreen::new_sampled`) are registered
//! as zero-copy native textures via [`EguiWgpuRenderer::register_native_texture`].

use std::collections::HashMap;
use std::num::NonZeroU64;

use gf_core::glam::UVec2;
use gf_gpu::{GpuContext, GpuError, Inputs, PipelineCache, ShaderLibrary};
use wgpu::{
    BindGroup, BindGroupLayout, BindingResource, BindingType, BlendComponent, BlendFactor,
    BlendOperation, BlendState, Buffer, BufferBindingType, BufferDescriptor, BufferUsages, Color,
    ColorTargetState, ColorWrites, CommandEncoder, Device, Extent3d, FilterMode, FragmentState,
    IndexFormat, LoadOp, MultisampleState, Operations, Origin3d, PipelineCompilationOptions,
    PipelineLayoutDescriptor, PrimitiveState, RenderPassColorAttachment, RenderPassDescriptor,
    RenderPipeline, RenderPipelineDescriptor, Sampler, SamplerBindingType, SamplerDescriptor,
    ShaderStages, StoreOp, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture, TextureAspect,
    TextureDescriptor, TextureDimension, TextureFormat, TextureSampleType, TextureUsages,
    TextureView, TextureViewDescriptor, TextureViewDimension, VertexAttribute, VertexBufferLayout,
    VertexFormat, VertexState, VertexStepMode,
};

use crate::error::EditorError;

const EGUI_SHADER_NAME: &str = "gf_editor_egui";
const EGUI_SHADER_SRC: &str = include_str!("shaders/egui.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct ScreenUniforms {
    screen_size_points: [f32; 2],
    _pad: [f32; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PipelineKey {
    format: String,
}

struct TextureEntry {
    texture: Option<Texture>,
    bind_group: BindGroup,
}

struct DrawBatch {
    texture_id: egui::TextureId,
    scissor: [u32; 4],
    index_offset: u32,
    index_count: u32,
    vertex_offset: i32,
}

/// Renders `egui` paint primitives and manages `egui` + native engine textures
/// on a shared [`GpuContext`].
pub struct EguiWgpuRenderer {
    library: ShaderLibrary,
    cache: PipelineCache<PipelineKey, RenderPipeline>,
    uniform_layout: BindGroupLayout,
    texture_layout: BindGroupLayout,
    uniform_buffer: Buffer,
    uniform_bind_group: BindGroup,
    linear_sampler: Sampler,
    nearest_sampler: Sampler,
    textures: HashMap<egui::TextureId, TextureEntry>,
    next_user_id: u64,
    vertex_buffer: Buffer,
    vertex_capacity: u64,
    index_buffer: Buffer,
    index_capacity: u64,
}

impl EguiWgpuRenderer {
    /// Creates a new `egui` renderer and validates its WGSL shader through `naga`.
    ///
    /// # Errors
    ///
    /// Returns [`EditorError::Gpu`] if shader validation fails.
    pub fn new(context: &GpuContext) -> Result<Self, EditorError> {
        let mut library = ShaderLibrary::new();
        library
            .update(EGUI_SHADER_NAME, EGUI_SHADER_SRC, context.shader_caps())
            .map_err(GpuError::from)?;

        let device = context.device();
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gf_editor egui uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(16),
                },
                count: None,
            }],
        });

        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("gf_editor egui texture"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("gf_editor egui screen uniforms"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gf_editor egui screen uniforms"),
            layout: &uniform_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let linear_sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("gf_editor egui linear sampler"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let nearest_sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("gf_editor egui nearest sampler"),
            mag_filter: FilterMode::Nearest,
            min_filter: FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let initial_vertex_cap = 64 * 1024;
        let initial_index_cap = 32 * 1024;
        let vertex_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("gf_editor egui vertices"),
            size: initial_vertex_cap,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let index_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("gf_editor egui indices"),
            size: initial_index_cap,
            usage: BufferUsages::INDEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            library,
            cache: PipelineCache::new(),
            uniform_layout,
            texture_layout,
            uniform_buffer,
            uniform_bind_group,
            linear_sampler,
            nearest_sampler,
            textures: HashMap::new(),
            next_user_id: 1,
            vertex_buffer,
            vertex_capacity: initial_vertex_cap,
            index_buffer,
            index_capacity: initial_index_cap,
        })
    }

    /// Applies `egui::TexturesDelta` updates (allocations, sub-region writes, and frees)
    /// and clears the delta so `epaint`'s drop check is satisfied.
    pub fn apply_textures_delta(&mut self, context: &GpuContext, delta: &mut egui::TexturesDelta) {
        let device = context.device();
        let queue = context.queue();

        for (id, deltas) in &delta.set {
            for image_delta in deltas {
                let egui::ImageData::Color(image) = &image_delta.image;
                let size = [
                    u32::try_from(image.resolution()[0]).unwrap_or(1),
                    u32::try_from(image.resolution()[1]).unwrap_or(1),
                ];
                let rgba: &[u8] = bytemuck::cast_slice(image.pixels());

                if let Some(pos) = image_delta.pos
                    && let Some(entry) = self.textures.get(id)
                    && let Some(texture) = &entry.texture
                {
                    queue.write_texture(
                        TexelCopyTextureInfo {
                            texture,
                            mip_level: 0,
                            origin: Origin3d {
                                x: u32::try_from(pos[0]).unwrap_or(0),
                                y: u32::try_from(pos[1]).unwrap_or(0),
                                z: 0,
                            },
                            aspect: TextureAspect::All,
                        },
                        rgba,
                        TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(size[0] * 4),
                            rows_per_image: Some(size[1]),
                        },
                        Extent3d {
                            width: size[0],
                            height: size[1],
                            depth_or_array_layers: 1,
                        },
                    );
                    continue;
                }

                let texture = device.create_texture(&TextureDescriptor {
                    label: Some("gf_editor egui texture"),
                    size: Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Rgba8UnormSrgb,
                    usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
                    view_formats: &[],
                    texture_binding_view_dimension: Some(TextureViewDimension::D2),
                });

                queue.write_texture(
                    TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: 0,
                        origin: Origin3d::ZERO,
                        aspect: TextureAspect::All,
                    },
                    rgba,
                    TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size[0] * 4),
                        rows_per_image: Some(size[1]),
                    },
                    Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                );

                let view = texture.create_view(&TextureViewDescriptor::default());
                let sampler = match image_delta.options.magnification {
                    egui::TextureFilter::Nearest => &self.nearest_sampler,
                    egui::TextureFilter::Linear => &self.linear_sampler,
                };
                let bind_group = self.create_texture_bind_group(device, &view, sampler);
                self.textures.insert(
                    *id,
                    TextureEntry {
                        texture: Some(texture),
                        bind_group,
                    },
                );
            }
        }

        for id in &delta.free {
            self.textures.remove(id);
        }
        delta.clear();
    }

    /// Registers an engine-owned [`TextureView`] as a zero-copy `egui::TextureId`.
    pub fn register_native_texture(
        &mut self,
        device: &Device,
        view: &TextureView,
        filter: FilterMode,
    ) -> egui::TextureId {
        let id = egui::TextureId::User(self.next_user_id);
        self.next_user_id = self.next_user_id.saturating_add(1);
        self.update_native_texture(id, device, view, filter);
        id
    }

    /// Re-binds an existing native `egui::TextureId` after an offscreen target resize.
    pub fn update_native_texture(
        &mut self,
        id: egui::TextureId,
        device: &Device,
        view: &TextureView,
        filter: FilterMode,
    ) {
        let sampler = match filter {
            FilterMode::Nearest => &self.nearest_sampler,
            FilterMode::Linear => &self.linear_sampler,
        };
        let bind_group = self.create_texture_bind_group(device, view, sampler);
        self.textures.insert(
            id,
            TextureEntry {
                texture: None,
                bind_group,
            },
        );
    }

    /// Frees a previously registered native texture ID.
    pub fn free_native_texture(&mut self, id: egui::TextureId) {
        self.textures.remove(&id);
    }

    /// Renders `egui` primitives into `target` in `target_format`.
    ///
    /// # Errors
    ///
    /// Returns [`EditorError::Gpu`] if the render pipeline cannot be built.
    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        context: &GpuContext,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        target_format: TextureFormat,
        primitives: &[egui::ClippedPrimitive],
        screen_px: UVec2,
        pixels_per_point: f32,
        clear_color: Option<Color>,
    ) -> Result<(), EditorError> {
        if screen_px.x == 0 || screen_px.y == 0 {
            return Ok(());
        }

        let ppp = pixels_per_point.max(0.1);
        #[allow(clippy::cast_precision_loss)]
        let uniforms = ScreenUniforms {
            screen_size_points: [screen_px.x as f32 / ppp, screen_px.y as f32 / ppp],
            _pad: [0.0, 0.0],
        };
        context
            .queue()
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let (vertices, indices, batches) = collect_batches(primitives, screen_px, ppp);

        self.ensure_buffers(context.device(), &vertices, &indices);
        if !vertices.is_empty() {
            context
                .queue()
                .write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&vertices));
        }
        if !indices.is_empty() {
            context
                .queue()
                .write_buffer(&self.index_buffer, 0, bytemuck::cast_slice(&indices));
        }

        let key = PipelineKey {
            format: format!("{target_format:?}"),
        };
        let Some(shader) = self.library.get(EGUI_SHADER_NAME) else {
            return Ok(());
        };
        let inputs = Inputs::empty().with_bytes(EGUI_SHADER_SRC.as_bytes());
        let pipeline = match self.cache.get_or_build(key, inputs, || {
            let shader_module =
                context
                    .device()
                    .create_shader_module(wgpu::ShaderModuleDescriptor {
                        label: Some(EGUI_SHADER_NAME),
                        source: shader.source(),
                    });
            Ok::<_, GpuError>(build_pipeline(
                context.device(),
                &shader_module,
                &self.uniform_layout,
                &self.texture_layout,
                target_format,
            ))
        }) {
            Ok(p) => p,
            Err(failure) => {
                if let Some(prev) = failure.previous {
                    prev
                } else {
                    return Err(EditorError::Platform(failure.error));
                }
            }
        };

        let load = match clear_color {
            Some(color) => LoadOp::Clear(color),
            None => LoadOp::Load,
        };
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("gf_editor egui pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load,
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.uniform_bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
        pass.set_index_buffer(self.index_buffer.slice(..), IndexFormat::Uint32);

        for batch in &batches {
            let Some(tex_entry) = self.textures.get(&batch.texture_id) else {
                continue;
            };
            pass.set_scissor_rect(
                batch.scissor[0],
                batch.scissor[1],
                batch.scissor[2],
                batch.scissor[3],
            );
            pass.set_bind_group(1, &tex_entry.bind_group, &[]);
            pass.draw_indexed(
                batch.index_offset..batch.index_offset + batch.index_count,
                batch.vertex_offset,
                0..1,
            );
        }

        Ok(())
    }

    fn create_texture_bind_group(
        &self,
        device: &Device,
        view: &TextureView,
        sampler: &Sampler,
    ) -> BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("gf_editor egui texture"),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    fn ensure_buffers(
        &mut self,
        device: &Device,
        vertices: &[egui::epaint::Vertex],
        indices: &[u32],
    ) {
        let v_bytes = u64::try_from(std::mem::size_of_val(vertices)).unwrap_or(0);
        if v_bytes > self.vertex_capacity {
            self.vertex_capacity = v_bytes.next_power_of_two();
            self.vertex_buffer = device.create_buffer(&BufferDescriptor {
                label: Some("gf_editor egui vertices"),
                size: self.vertex_capacity,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        let i_bytes = u64::try_from(std::mem::size_of_val(indices)).unwrap_or(0);
        if i_bytes > self.index_capacity {
            self.index_capacity = i_bytes.next_power_of_two();
            self.index_buffer = device.create_buffer(&BufferDescriptor {
                label: Some("gf_editor egui indices"),
                size: self.index_capacity,
                usage: BufferUsages::INDEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
    }
}

fn collect_batches(
    primitives: &[egui::ClippedPrimitive],
    screen_px: UVec2,
    pixels_per_point: f32,
) -> (Vec<egui::epaint::Vertex>, Vec<u32>, Vec<DrawBatch>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut batches = Vec::new();

    for clipped in primitives {
        let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
            continue;
        };
        if mesh.vertices.is_empty() || mesh.indices.is_empty() {
            continue;
        }
        let Some(scissor) = clamp_scissor(clipped.clip_rect, screen_px, pixels_per_point) else {
            continue;
        };

        let vertex_offset = i32::try_from(vertices.len()).unwrap_or(i32::MAX);
        let index_offset = u32::try_from(indices.len()).unwrap_or(u32::MAX);
        let index_count = u32::try_from(mesh.indices.len()).unwrap_or(0);
        vertices.extend_from_slice(&mesh.vertices);
        indices.extend_from_slice(&mesh.indices);
        batches.push(DrawBatch {
            texture_id: mesh.texture_id,
            scissor,
            index_offset,
            index_count,
            vertex_offset,
        });
    }

    (vertices, indices, batches)
}

fn clamp_scissor(clip: egui::Rect, screen_px: UVec2, pixels_per_point: f32) -> Option<[u32; 4]> {
    let min_x = (clip.min.x * pixels_per_point).floor().max(0.0);
    let min_y = (clip.min.y * pixels_per_point).floor().max(0.0);
    let max_x = (clip.max.x * pixels_per_point).ceil().max(0.0);
    let max_y = (clip.max.y * pixels_per_point).ceil().max(0.0);

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let x0 = (min_x as u32).min(screen_px.x);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let y0 = (min_y as u32).min(screen_px.y);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let x1 = (max_x as u32).min(screen_px.x);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let y1 = (max_y as u32).min(screen_px.y);

    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some([x0, y0, x1 - x0, y1 - y0])
}

fn build_pipeline(
    device: &Device,
    module: &wgpu::ShaderModule,
    uniform_layout: &BindGroupLayout,
    texture_layout: &BindGroupLayout,
    target_format: TextureFormat,
) -> RenderPipeline {
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some("gf_editor egui pipeline layout"),
        bind_group_layouts: &[Some(uniform_layout), Some(texture_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&RenderPipelineDescriptor {
        label: Some("gf_editor egui pipeline"),
        layout: Some(&layout),
        vertex: VertexState {
            module,
            entry_point: Some("vs_main"),
            compilation_options: PipelineCompilationOptions::default(),
            buffers: &[Some(VertexBufferLayout {
                array_stride: u64::try_from(std::mem::size_of::<egui::epaint::Vertex>())
                    .unwrap_or(20),
                step_mode: VertexStepMode::Vertex,
                attributes: &[
                    VertexAttribute {
                        format: VertexFormat::Float32x2,
                        offset: 0,
                        shader_location: 0,
                    },
                    VertexAttribute {
                        format: VertexFormat::Float32x2,
                        offset: 8,
                        shader_location: 1,
                    },
                    VertexAttribute {
                        format: VertexFormat::Uint32,
                        offset: 16,
                        shader_location: 2,
                    },
                ],
            })],
        },
        fragment: Some(FragmentState {
            module,
            entry_point: Some("fs_main"),
            compilation_options: PipelineCompilationOptions::default(),
            targets: &[Some(ColorTargetState {
                format: target_format,
                blend: Some(BlendState {
                    color: BlendComponent {
                        src_factor: BlendFactor::One,
                        dst_factor: BlendFactor::OneMinusSrcAlpha,
                        operation: BlendOperation::Add,
                    },
                    alpha: BlendComponent {
                        src_factor: BlendFactor::One,
                        dst_factor: BlendFactor::OneMinusSrcAlpha,
                        operation: BlendOperation::Add,
                    },
                }),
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

#[cfg(test)]
mod tests {
    use super::*;
    use gf_gpu::config::GpuConfig;
    use gf_render::Offscreen;
    use wgpu::{CommandEncoderDescriptor, TextureFormat};

    #[test]
    fn egui_vertex_layout_matches_shader_stride() {
        assert_eq!(std::mem::size_of::<egui::epaint::Vertex>(), 20);
    }

    #[allow(clippy::too_many_lines)]
    #[test]
    fn offscreen_scene_texture_renders_inside_egui_panel_and_resizes() {
        let Ok(context) = GpuContext::new(&GpuConfig::default()) else {
            tracing::warn!("no GPU adapter available; skipping S5 device test");
            return;
        };

        let mut renderer = EguiWgpuRenderer::new(&context).expect("egui renderer");
        let egui_ctx = egui::Context::default();

        // 1. Create a 64x64 offscreen texture filled with bright green via clear pass.
        let mut scene_target = Offscreen::new_sampled(
            context.device(),
            UVec2::new(64, 64),
            TextureFormat::Rgba8UnormSrgb,
        );
        let native_id = renderer.register_native_texture(
            context.device(),
            scene_target.view(),
            FilterMode::Nearest,
        );

        for (win_size, scene_size, green_val) in [
            (UVec2::new(320, 240), UVec2::new(64, 64), 0.8_f64),
            (UVec2::new(480, 320), UVec2::new(128, 96), 0.6_f64),
        ] {
            if scene_target.size() != scene_size {
                scene_target = Offscreen::new_sampled(
                    context.device(),
                    scene_size,
                    TextureFormat::Rgba8UnormSrgb,
                );
                renderer.update_native_texture(
                    native_id,
                    context.device(),
                    scene_target.view(),
                    FilterMode::Nearest,
                );
            }

            let mut encoder = context
                .device()
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("s5 test"),
                });
            {
                let _clear_pass = encoder.begin_render_pass(&RenderPassDescriptor {
                    label: Some("s5 scene clear"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: scene_target.view(),
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(Color {
                                r: 0.0,
                                g: green_val,
                                b: 0.0,
                                a: 1.0,
                            }),
                            store: StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
            }

            #[allow(clippy::cast_precision_loss)]
            let raw_input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(win_size.x as f32, win_size.y as f32),
                )),
                ..Default::default()
            };
            let mut output = egui_ctx.run_ui(raw_input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    #[allow(clippy::cast_precision_loss)]
                    ui.image((
                        native_id,
                        egui::vec2(scene_size.x as f32, scene_size.y as f32),
                    ));
                });
            });

            renderer.apply_textures_delta(&context, &mut output.textures_delta);
            let primitives = egui_ctx.tessellate(output.shapes, output.pixels_per_point);

            let editor_out = Offscreen::new_with_format(
                context.device(),
                win_size,
                TextureFormat::Rgba8UnormSrgb,
            );
            renderer
                .render(
                    &context,
                    &mut encoder,
                    editor_out.view(),
                    TextureFormat::Rgba8UnormSrgb,
                    &primitives,
                    win_size,
                    output.pixels_per_point,
                    Some(Color::BLACK),
                )
                .expect("render egui frame");
            context.queue().submit([encoder.finish()]);

            let pixels = editor_out.read(&context).expect("readback");
            let has_green = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[1] > 150 && px[0] < 80 && px[2] < 80);
            assert!(
                has_green,
                "expected offscreen scene green pixels inside egui panel at {win_size:?}"
            );
        }
    }
}
