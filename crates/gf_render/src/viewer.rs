//! The debug view of the G-buffer.
//!
//! Before the glyphize pass turns the G-buffer into glyphs, the picture
//! of the world lives in the four targets of the G-buffer, and the only
//! way to see it is to put one of them on the screen as it is. That is
//! what this pass is for, and it is the debug G-buffer viewer of the
//! milestone (docs/architecture.md 17): one fullscreen draw that samples
//! a target and shows it, the way it is stored.
//!
//! The colour target is shown as it was authored, the normal as the
//! normal map it is stored as, the depth as a grey from near to far, and
//! the material as a colour of its own, so that a boundary between two
//! materials is a boundary between two colours. These are views for the
//! person making the game, not a look: nothing here is a promise about
//! how the world will finally read.

use std::num::NonZeroU64;

use gf_gpu::{GpuContext, Inputs, PipelineCache, ShaderLibrary};
use wgpu::{
    BindGroupLayout, BindingType, Buffer, BufferBindingType, BufferUsages, Color, ColorTargetState,
    Device, FragmentState, MultisampleState, PipelineCompilationOptions, PrimitiveState,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    Sampler, SamplerBindingType, ShaderModuleDescriptor, ShaderStages, TextureFormat,
    TextureSampleType, TextureView, TextureViewDimension, VertexState,
};

use crate::error::RenderError;

/// The name the view shader is known by.
pub const VIEW_SHADER_NAME: &str = "view";

/// The body of the pass.
const PASS_BODY: &str = include_str!("shaders/view.wgsl");

/// Which way a target of the G-buffer is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewMode {
    /// The colour of the surfaces, as it was authored.
    Albedo,
    /// The way the surfaces face, as the normal map they are stored as.
    Normal,
    /// How far away the surfaces are: near is dark, far is light.
    Depth,
    /// Which material the surfaces are: one colour per material.
    Material,
    /// The world lit, the way the lighting pass left it.
    Lit,
    /// The emissive glow source of the G-buffer.
    Emissive,
    /// How much of the light reaches a surface: white is the light, black
    /// is the shadow.
    Shadow,
}

impl ViewMode {
    /// The number the shader knows the mode by.
    #[must_use]
    pub const fn index(self) -> u32 {
        match self {
            Self::Albedo => 0,
            Self::Normal => 1,
            Self::Depth => 2,
            Self::Material => 3,
            Self::Lit => 4,
            Self::Emissive => 5,
            Self::Shadow => 6,
        }
    }

    /// Whether the target is one of whole numbers, which is sampled
    /// differently from one of floats.
    #[must_use]
    pub const fn reads_whole_numbers(self) -> bool {
        matches!(self, Self::Material)
    }
}

/// The uniforms of the pass.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ViewUniforms {
    /// Which way the target is shown, as the shader knows it.
    pub mode: u32,
    /// The depth that reads as white.
    pub depth_scale: f32,
    /// How bright the lit target is before the tone map.
    pub exposure: f32,
    /// Padding, so that the struct is a whole number of sixteen bytes.
    pub padding: f32,
}

/// The layouts of the pass: the uniforms, and the two shapes of target.
struct ViewLayouts {
    uniform: BindGroupLayout,
    float: BindGroupLayout,
    whole: BindGroupLayout,
}

/// The key a pipeline is cached under.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ViewKey {
    /// The format the pipeline draws into.
    format: String,
    /// Whether the target sampled is one of whole numbers.
    whole_numbers: bool,
}

/// The pass that shows one target of the G-buffer on the screen.
///
/// The shader is validated when the pass is made, and the pipeline is
/// built the first time a format is shown and kept for the next time
/// (docs/architecture.md 8.9).
pub struct ViewPass {
    device: Device,
    library: ShaderLibrary,
    cache: PipelineCache<ViewKey, RenderPipeline>,
    layouts: ViewLayouts,
    sampler: Sampler,
    uniforms: Buffer,
}

impl ViewPass {
    /// Creates the pass and validates its shader.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader does not validate.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        library
            .update(VIEW_SHADER_NAME, PASS_BODY, context.shader_caps())
            .map_err(|error| RenderError::Shader {
                name: error.name().to_owned(),
                message: error.message().to_owned(),
            })?;

        let device = context.device().clone();

        // The uniforms, the same for both of the paths of the shader.
        let uniform_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view uniforms"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(16),
                },
                count: None,
            }],
        });

        // The path that samples a target of floats: the colour, the
        // normal and the depth.
        let float_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view float target"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(16),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::NonFiltering),
                    count: None,
                },
            ],
        });

        // The path that reads a target of whole numbers: the material.
        // A target like that is not sampled; its texels are read. It is
        // the second group of the layout, next to the uniforms.
        let whole_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("view whole target"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::FRAGMENT,
                ty: BindingType::Texture {
                    sample_type: TextureSampleType::Uint,
                    view_dimension: TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });

        let layouts = ViewLayouts {
            uniform: uniform_layout,
            float: float_layout,
            whole: whole_layout,
        };

        // The values of the target are data, not a picture to smooth.
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("gbuffer view"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("view uniforms"),
            size: 16,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            device,
            library,
            cache: PipelineCache::new(),
            layouts,
            sampler,
            uniforms,
        })
    }

    /// Shows one target of the G-buffer in a target of the window.
    ///
    /// The `depth_scale` is the depth that reads as white in the depth
    /// view; the `exposure` is how bright the lit target is before the
    /// tone map. The other views use neither.
    ///
    /// # Errors
    ///
    /// Returns an error when the pipeline cannot be built.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        context: &GpuContext,
        target: &TextureView,
        source: &TextureView,
        mode: ViewMode,
        depth_scale: f32,
        exposure: f32,
        format: TextureFormat,
    ) -> Result<(), RenderError> {
        let pipeline = Self::pipeline(
            &self.device,
            &self.library,
            &self.layouts,
            &mut self.cache,
            mode,
            format,
        )?;

        let uniforms = ViewUniforms {
            mode: mode.index(),
            depth_scale: if depth_scale.is_finite() && depth_scale > 0.0 {
                depth_scale
            } else {
                1.0
            },
            exposure: if exposure.is_finite() && exposure > 0.0 {
                exposure
            } else {
                1.0
            },
            padding: 0.0,
        };
        context
            .queue()
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));

        let uniform_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("view uniforms"),
            layout: &self.layouts.uniform,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: self.uniforms.as_entire_binding(),
            }],
        });
        let source_group = if mode.reads_whole_numbers() {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("view target"),
                layout: &self.layouts.whole,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source),
                }],
            })
        } else {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("view target"),
                layout: &self.layouts.float,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniforms.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(source),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(VIEW_SHADER_NAME),
            });
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(VIEW_SHADER_NAME),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            if mode.reads_whole_numbers() {
                pass.set_bind_group(0, &uniform_group, &[]);
                pass.set_bind_group(1, &source_group, &[]);
            } else {
                pass.set_bind_group(0, &source_group, &[]);
            }
            pass.draw(0..3, 0..1);
        }
        context.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// The pipeline for a mode and a format, built when it is needed.
    ///
    /// The parts of the pass the pipeline is built from are handed over
    /// one by one, so that the draw that asks for it can use the other
    /// parts of the pass while the pipeline is out of the cache.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader is missing or the pipeline
    /// cannot be built.
    fn pipeline<'p>(
        device: &Device,
        library: &ShaderLibrary,
        layouts: &ViewLayouts,
        cache: &'p mut PipelineCache<ViewKey, RenderPipeline>,
        mode: ViewMode,
        format: TextureFormat,
    ) -> Result<&'p RenderPipeline, RenderError> {
        let source = library
            .get(VIEW_SHADER_NAME)
            .ok_or_else(|| RenderError::MissingShader {
                name: VIEW_SHADER_NAME.to_owned(),
            })?
            .source();

        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(VIEW_SHADER_NAME),
            source,
        });

        let whole_numbers = mode.reads_whole_numbers();
        let pipeline_layout = if whole_numbers {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(VIEW_SHADER_NAME),
                bind_group_layouts: &[Some(&layouts.uniform), Some(&layouts.whole)],
                immediate_size: 0,
            })
        } else {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(VIEW_SHADER_NAME),
                bind_group_layouts: &[Some(&layouts.float)],
                immediate_size: 0,
            })
        };

        let key = ViewKey {
            format: format!("{format:?}"),
            whole_numbers,
        };
        let inputs = Inputs::empty()
            .with_bytes(PASS_BODY.as_bytes())
            .with_bytes(format!("{format:?}").as_bytes())
            .with_bytes(&[u8::from(whole_numbers)]);

        cache
            .get_or_build(key, inputs, || -> Result<RenderPipeline, RenderError> {
                Ok(device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(VIEW_SHADER_NAME),
                    layout: Some(&pipeline_layout),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some("vs_main"),
                        compilation_options: PipelineCompilationOptions::default(),
                        buffers: &[],
                    },
                    fragment: Some(FragmentState {
                        module: &module,
                        entry_point: Some(if whole_numbers {
                            "fs_whole"
                        } else {
                            "fs_float"
                        }),
                        compilation_options: PipelineCompilationOptions::default(),
                        targets: &[Some(ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                }))
            })
            .map_err(|failure| RenderError::Pipeline {
                message: failure.error.clone(),
            })
    }
}
