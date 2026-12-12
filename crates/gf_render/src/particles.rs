//! Sub-cell free-glyph particles (`FreeGlyphPass` and cosmetic `ParticleSystem`).
//!
//! Particles are cosmetic render-side state (`docs/architecture.md` §8.6)
//! driven by [`RenderRng`] so they never perturb deterministic simulation.

use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use gf_cellgrid::color::Rgba8;
use gf_core::glam::{IVec2, UVec2, Vec2};
use gf_core::random::RenderRng;
use gf_gpu::{FrameTimer, GpuContext, Inputs, PipelineCache, ShaderLibrary};
use gf_world::settings::GraphicsSettings;
use wgpu::{
    BindGroupLayout, BindingType, BlendComponent, BlendFactor, BlendOperation, BlendState, Buffer,
    BufferBindingType, BufferDescriptor, BufferUsages, ColorTargetState, ColorWrites,
    CommandEncoder, Device, FragmentState, LoadOp, MultisampleState, Operations,
    PipelineCompilationOptions, PipelineLayoutDescriptor, PrimitiveState, Queue,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    ShaderModuleDescriptor, ShaderStages, StoreOp, TextureFormat, TextureSampleType, TextureView,
    TextureViewDimension, VertexState,
};

use crate::error::RenderError;
use crate::upload::AtlasTexture;

/// Maximum number of free glyphs rendered in a single frame.
pub const MAX_FREE_GLYPHS: usize = 4096;

/// Shader name in [`ShaderLibrary`].
pub const SHADER_NAME: &str = "free_glyph";

const SHADER_BODY: &str = include_str!("shaders/free_glyph.wgsl");

/// A single sub-cell positioned glyph (`docs/architecture.md` §8.6, §8.10).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FreeGlyph {
    /// Top-left position in physical pixels.
    pub pos_px: Vec2,
    /// Rendered quad size in physical pixels.
    pub size_px: Vec2,
    /// Atlas glyph index.
    pub glyph: u32,
    /// Foreground sRGB color.
    pub fg: Rgba8,
    /// Extra linear HDR glow multiplier (`0.0` = none).
    pub glow: f32,
}

/// GPU instance struct for `free_glyph.wgsl` (32 bytes, 16-byte aligned).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuFreeGlyph {
    /// Top-left position in physical pixels.
    pub pos_px: [f32; 2],
    /// Size in physical pixels.
    pub size_px: [f32; 2],
    /// Atlas glyph index.
    pub glyph: u32,
    /// Packed sRGB RGBA8 foreground color.
    pub fg: u32,
    /// Extra HDR glow boost.
    pub glow: f32,
    /// Padding to 32 bytes.
    _pad: u32,
}

impl From<&FreeGlyph> for GpuFreeGlyph {
    fn from(g: &FreeGlyph) -> Self {
        Self {
            pos_px: [g.pos_px.x, g.pos_px.y],
            size_px: [g.size_px.x, g.size_px.y],
            glyph: g.glyph,
            fg: g.fg.pack(),
            glow: g.glow,
            _pad: 0,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct FreeGlyphUniforms {
    viewport_px: [f32; 2],
    origin_offset_px: [f32; 2],
    atlas_cols: u32,
    _pad0: u32,
    atlas_cell_px: [u32; 2],
}

/// Cosmetic particle state for [`ParticleSystem`].
#[derive(Clone, Debug)]
struct Particle {
    pos_px: Vec2,
    vel_px: Vec2,
    size_px: Vec2,
    glyph: u32,
    fg: Rgba8,
    glow: f32,
    age: f32,
    lifetime: f32,
}

/// CPU cosmetic particle simulator driven by [`RenderRng`].
#[derive(Clone, Debug)]
pub struct ParticleSystem {
    rng: RenderRng,
    particles: Vec<Particle>,
}

impl Default for ParticleSystem {
    fn default() -> Self {
        Self::new(0x7061_7274_6963_6c65)
    }
}

impl ParticleSystem {
    /// Creates a new cosmetic particle system seeded with `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self {
            rng: RenderRng::from_seed(seed),
            particles: Vec::new(),
        }
    }

    /// Number of currently live particles.
    #[must_use]
    pub fn len(&self) -> usize {
        self.particles.len()
    }

    /// Returns `true` when there are no live particles.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
    }

    /// Spawns `count` particles around `center_px` if motion effects are enabled.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_burst(
        &mut self,
        center_px: Vec2,
        size_px: Vec2,
        glyphs: &[u32],
        fg: Rgba8,
        glow: f32,
        count: usize,
        settings: &GraphicsSettings,
    ) {
        if glyphs.is_empty() || settings.effective_motion_intensity() <= 1e-4 {
            return;
        }
        let room = MAX_FREE_GLYPHS.saturating_sub(self.particles.len());
        for _ in 0..count.min(room) {
            let angle = self.rng.range_f32(0.0, std::f32::consts::TAU);
            let speed = self.rng.range_f32(12.0, 48.0);
            let idx = usize::try_from(self.rng.next_u32()).unwrap_or(0) % glyphs.len();
            let lifetime = self.rng.range_f32(0.4, 1.1);
            self.particles.push(Particle {
                pos_px: center_px
                    + Vec2::new(self.rng.range_f32(-6.0, 6.0), self.rng.range_f32(-6.0, 6.0)),
                vel_px: Vec2::new(angle.cos() * speed, angle.sin() * speed - 18.0),
                size_px,
                glyph: glyphs[idx],
                fg,
                glow,
                age: 0.0,
                lifetime,
            });
        }
    }

    /// Advances particles by `dt_secs`. Clears/freezes when `reduce_motion` is enabled.
    pub fn step(&mut self, dt_secs: f32, settings: &GraphicsSettings) {
        if settings.effective_motion_intensity() <= 1e-4 {
            self.particles.clear();
            return;
        }
        for p in &mut self.particles {
            p.age += dt_secs;
            p.pos_px += p.vel_px * dt_secs;
        }
        self.particles.retain(|p| p.age < p.lifetime);
    }

    /// Converts live particles into [`FreeGlyph`] instances for rendering.
    #[must_use]
    pub fn to_free_glyphs(&self) -> Vec<FreeGlyph> {
        self.particles
            .iter()
            .take(MAX_FREE_GLYPHS)
            .map(|p| {
                let fade = (1.0 - (p.age / p.lifetime).clamp(0.0, 1.0)).clamp(0.0, 1.0);
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let a = (f32::from(p.fg.a) * fade).round() as u8;
                FreeGlyph {
                    pos_px: p.pos_px,
                    size_px: p.size_px,
                    glyph: p.glyph,
                    fg: Rgba8::new(p.fg.r, p.fg.g, p.fg.b, a),
                    glow: p.glow,
                }
            })
            .collect()
    }
}

/// Instanced quad pass drawing [`FreeGlyph`]s into `world_color`.
pub struct FreeGlyphPass {
    device: Device,
    library: ShaderLibrary,
    cache: PipelineCache<String, RenderPipeline>,
    layout: BindGroupLayout,
    uniform_buffer: Buffer,
    instance_buffer: Buffer,
}

impl FreeGlyphPass {
    /// Creates and validates the free-glyph render pass.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Shader`] if `free_glyph.wgsl` fails validation.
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
                    visibility: ShaderStages::VERTEX | ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            u64::try_from(std::mem::size_of::<FreeGlyphUniforms>()).unwrap_or(32),
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::VERTEX,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            u64::try_from(std::mem::size_of::<GpuFreeGlyph>()).unwrap_or(32),
                        ),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let uniform_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("free_glyph_uniforms"),
            size: u64::try_from(std::mem::size_of::<FreeGlyphUniforms>()).unwrap_or(32),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let instance_buffer = device.create_buffer(&BufferDescriptor {
            label: Some("free_glyph_instances"),
            size: u64::try_from(MAX_FREE_GLYPHS * std::mem::size_of::<GpuFreeGlyph>())
                .unwrap_or(4096 * 32),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            device,
            library,
            cache: PipelineCache::new(),
            layout,
            uniform_buffer,
            instance_buffer,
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
        let alpha_blend = BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::SrcAlpha,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::One,
                dst_factor: BlendFactor::OneMinusSrcAlpha,
                operation: BlendOperation::Add,
            },
        };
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
                                blend: Some(alpha_blend),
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

    /// Draws `glyphs` over `target` (`LoadOp::Load`), shifted by `origin_offset_px`.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError`] if pipeline compilation fails.
    #[allow(clippy::cast_precision_loss, clippy::too_many_arguments)]
    pub fn record(
        &mut self,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        target: &TextureView,
        format: TextureFormat,
        viewport_px: UVec2,
        origin_offset_px: IVec2,
        atlas: &AtlasTexture,
        atlas_cols: u32,
        atlas_cell_px: UVec2,
        glyphs: &[FreeGlyph],
        timer: Option<&FrameTimer>,
        part: u32,
    ) -> Result<(), RenderError> {
        if glyphs.is_empty() || viewport_px.x == 0 || viewport_px.y == 0 {
            return Ok(());
        }

        let count = glyphs.len().min(MAX_FREE_GLYPHS);
        let gpu_instances: Vec<GpuFreeGlyph> =
            glyphs[..count].iter().map(GpuFreeGlyph::from).collect();
        queue.write_buffer(
            &self.instance_buffer,
            0,
            bytemuck::cast_slice(&gpu_instances),
        );

        let uniforms = FreeGlyphUniforms {
            viewport_px: [viewport_px.x as f32, viewport_px.y as f32],
            origin_offset_px: [origin_offset_px.x as f32, origin_offset_px.y as f32],
            atlas_cols,
            _pad0: 0,
            atlas_cell_px: [atlas_cell_px.x, atlas_cell_px.y],
        };
        queue.write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("free_glyph_bg"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.instance_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(atlas.view()),
                },
            ],
        });

        let pipeline = self.pipeline(format)?;
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some(SHADER_NAME),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: timer.and_then(|t| t.writes(part)),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.draw(0..6, 0..u32::try_from(count).unwrap_or(0));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_free_glyph_and_uniforms_are_32_bytes() {
        assert_eq!(std::mem::size_of::<GpuFreeGlyph>(), 32);
        assert_eq!(std::mem::size_of::<FreeGlyphUniforms>(), 32);
    }

    #[test]
    fn particle_system_is_deterministic_and_respects_reduce_motion() {
        let active = GraphicsSettings::default();
        let mut a = ParticleSystem::new(42);
        let mut b = ParticleSystem::new(42);
        a.spawn_burst(
            Vec2::new(100.0, 100.0),
            Vec2::new(6.0, 12.0),
            &[1, 2, 3],
            Rgba8::WHITE,
            0.5,
            8,
            &active,
        );
        b.spawn_burst(
            Vec2::new(100.0, 100.0),
            Vec2::new(6.0, 12.0),
            &[1, 2, 3],
            Rgba8::WHITE,
            0.5,
            8,
            &active,
        );
        a.step(0.1, &active);
        b.step(0.1, &active);
        assert_eq!(a.len(), 8);
        assert_eq!(a.to_free_glyphs(), b.to_free_glyphs());

        let reduced = GraphicsSettings {
            reduce_motion: true,
            ..Default::default()
        };
        a.step(0.1, &reduced);
        assert!(a.is_empty());
    }
}
