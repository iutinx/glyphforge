//! The water pass: what is below the surface, shaded (ADR 0009, D5).
//!
//! The water is not a surface that is drawn and blended: the G-buffer is
//! opaque, so a body of water is a post pass over it
//! (docs/architecture.md 8.1, 8.4.2). The lighting has already run; this
//! pass takes the lit colour of a pixel and the place of the surface it
//! shows, and shades what is under the water:
//!
//! - the colour is absorbed toward the water's own over the path the ray
//!   travelled through it, `1 - e^(-kA * path)`, so the deep bed goes the
//!   colour of the water;
//! - the visibility falls with that path, `e^(-kV * path)`, and goes to
//!   the `water.visibility` target for the glyphize to fade the glyphs
//!   with the depth (M13g).
//!
//! The place of the surface is the inverse of the projection, the formula
//! `lighting.wgsl` already has. The ray through a pixel runs forward and
//! down, so the place where it crosses the surface of the water is
//! **ahead** of the surface the pixel shows, and the mask is sampled
//! there — the mask is on the ground, not on the screen, which is what
//! lets a fish over the lake be underwater without being the lake.
//!
//! The pass writes two targets: the shaded colour (which the glyphize
//! reads in place of the lit one) and the visibility + glint of the
//! pixel. A scene with no body of water, or a body over no tile, runs
//! neither the pass nor the targets.

use std::num::NonZeroU64;

use gf_core::fixed::SUB;
use gf_core::glam::UVec2;
use gf_gpu::{GpuContext, Inputs, PipelineCache, ShaderLibrary};
use gf_world::settings::WaterSettings;
use wgpu::{
    BindGroupLayout, BindingType, Buffer, BufferBindingType, BufferUsages, Color, ColorTargetState,
    Device, Extent3d, FragmentState, LoadOp, MultisampleState, PipelineCompilationOptions,
    PrimitiveState, RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline,
    RenderPipelineDescriptor, ShaderModuleDescriptor, ShaderStages, StoreOp, TexelCopyBufferLayout,
    TexelCopyTextureInfo, Texture, TextureAspect, TextureDescriptor, TextureFormat, TextureUsages,
    TextureView, TextureViewDescriptor, TextureViewDimension, VertexState,
};

use crate::error::RenderError;
use crate::extract::{ExtractedCamera, ExtractedWaterBody};
use crate::gbuffer::GBuffer;
use crate::lighting::LitTarget;
use crate::scene::WaterRegion;

/// The name the water shader is known by.
pub const WATER_SHADER_NAME: &str = "water";

/// The body of the pass.
const PASS_BODY: &str = include_str!("shaders/water.wgsl");

/// The format of the visibility target: the visibility and the glint of a
/// pixel, of eight bits each (docs/architecture.md 8.3).
pub const WATER_VISIBILITY_FORMAT: TextureFormat = TextureFormat::Rg8Unorm;

/// The size of the frame uniform, in bytes.
pub const WATER_UNIFORM_SIZE: u64 = 96;

/// The material that has no exemption from the absorption.
pub const NO_EXEMPT_MATERIAL: u32 = u32::MAX;

/// The uniforms of the pass: the picture, the camera, the projection, the
/// water and the mask.
///
/// The layout is the one the shader reads, and the offsets are checked by
/// the tests, the way the layer uniforms are (docs/architecture.md 8.4).
/// The three `vec2`s come first and the `vec4` follows them on a
/// sixteen-byte edge, which is the alignment the shader's uniform space
/// asks for.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WaterUniforms {
    /// How many pixels the picture is, wide and tall.
    pub size: [f32; 2],
    /// Where the camera is on the ground, in units.
    pub camera: [f32; 2],
    /// Where the tile `(0, 0)` of the water mask stands, in units.
    pub mask_origin: [f32; 2],
    /// How many tiles the water mask is wide and deep.
    pub mask_size: [f32; 2],
    /// The colour the water absorbs toward, in linear light. The fourth
    /// number is not used.
    pub water_colour: [f32; 4],
    /// How many pixels a unit of the world is, with the zoom.
    pub scale: f32,
    /// How much a step forward is on the screen, compared with a step to
    /// the right.
    pub k_depth: f32,
    /// How much a step up is on the screen.
    pub k_height: f32,
    /// How much a step forward counts in the depth.
    pub depth_a: f32,
    /// How much a step up counts in the depth.
    pub depth_b: f32,
    /// How high the camera is, in units.
    pub camera_height: f32,
    /// How high the surface of the water stands, in units.
    pub level: f32,
    /// How much the water absorbs over a unit of path.
    pub absorption_k: f32,
    /// How fast the visibility falls over a unit of path.
    pub visibility_k: f32,
    /// Which material absorbs less than the rest; [`NO_EXEMPT_MATERIAL`]
    /// is none.
    pub exempt_material: u32,
    /// How much of the absorption that material takes, out of one.
    pub exempt_factor: f32,
    /// Padding, so that the uniform is a whole number of sixteen bytes.
    pub padding: f32,
}

impl WaterUniforms {
    /// The uniform of a frame of water.
    #[must_use]
    pub fn new(
        size: UVec2,
        camera: &ExtractedCamera,
        region: &WaterRegion,
        body: &ExtractedWaterBody,
        settings: &WaterSettings,
    ) -> Self {
        let projection = camera.projection;
        let colour = settings.water_colour.to_linear();
        Self {
            size: [as_f32(i64::from(size.x)), as_f32(i64::from(size.y))],
            camera: [
                units(f64::from(camera.position.x) / f64::from(SUB)),
                units(f64::from(camera.position.y) / f64::from(SUB)),
            ],
            mask_origin: [
                units(f64::from(region.origin.x) / f64::from(SUB)),
                units(f64::from(region.origin.y) / f64::from(SUB)),
            ],
            mask_size: [
                as_f32(i64::from(region.columns)),
                as_f32(i64::from(region.rows)),
            ],
            water_colour: [units(colour[0]), units(colour[1]), units(colour[2]), 0.0],
            scale: projection.scale(camera.zoom),
            k_depth: projection.k_depth,
            k_height: projection.k_height,
            depth_a: projection.depth_a,
            depth_b: projection.depth_b,
            camera_height: units(f64::from(camera.height) / f64::from(SUB)),
            level: units(f64::from(body.level) / f64::from(SUB)),
            absorption_k: settings.absorption_k,
            visibility_k: settings.visibility_k,
            exempt_material: settings
                .exemption
                .map_or(NO_EXEMPT_MATERIAL, |exemption| exemption.material),
            exempt_factor: settings.exemption.map_or(1.0, |exemption| exemption.factor),
            padding: 0.0,
        }
    }
}

/// The path a ray travels through the water to reach a surface at `z`.
///
/// `None` when the surface is at or above the level — there is no water
/// over it — or when the projection has no depth on the screen to run a
/// ray with. The ray runs along `(k_height, -k_depth)`, so the way along
/// it is the drop divided by the depth part of that direction.
#[must_use]
pub fn water_path(z: f32, level: f32, k_depth: f32, k_height: f32) -> Option<f32> {
    if k_depth <= 1.0e-6 || z >= level {
        return None;
    }
    let ray = (k_depth * k_depth + k_height * k_height).sqrt();
    Some((level - z) * ray / k_depth)
}

/// How much of the colour the water takes, and how visible what is under
/// it stays, over a path through it.
///
/// The CPU side of the shader, so a device test can hold the two together
/// (docs/architecture.md 8.9): the same formula, the same numbers.
#[must_use]
pub fn water_terms(path: f32, absorption_k: f32, visibility_k: f32, exemption: f32) -> (f32, f32) {
    let absorbed = (1.0 - (-absorption_k * path).exp()) * exemption;
    let visibility = (-visibility_k * path).exp();
    (absorbed, visibility)
}

/// The visibility of a picture: what the glyphize fades the glyphs with.
///
/// The red channel is the visibility of the pixel, out of one, and the
/// green one is its glint (M13f2 fills that in). A target that is cleared
/// is a picture with nothing under the water: fully visible, no glint.
pub struct VisibilityTarget {
    texture: Texture,
    view: TextureView,
    size: UVec2,
}

impl VisibilityTarget {
    /// Makes the target of a picture.
    #[must_use]
    pub fn new(device: &Device, size: UVec2) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("water visibility"),
            size: Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: WATER_VISIBILITY_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_SRC
                | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: Some(TextureViewDimension::D2),
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        Self {
            texture,
            view,
            size,
        }
    }

    /// Makes the target the size of a new picture.
    pub fn resize(&mut self, device: &Device, size: UVec2) {
        if size == self.size {
            return;
        }
        *self = Self::new(device, size);
    }

    /// The view a pass draws into.
    #[must_use]
    pub const fn view(&self) -> &TextureView {
        &self.view
    }

    /// The texture, for the readback.
    #[must_use]
    pub const fn texture(&self) -> &Texture {
        &self.texture
    }

    /// The size of the picture, in pixels.
    #[must_use]
    pub const fn size(&self) -> UVec2 {
        self.size
    }
}

/// The mask of the water, on the GPU.
///
/// One byte a tile, the way [`WaterRegion`] holds it: 255 is water, zero
/// is not. The pass reads the texel of the place where the ray crosses
/// the surface, so the texture is read, not sampled — no sampler, no
/// filtering.
pub struct WaterMask {
    texture: Texture,
    view: TextureView,
    /// How many tiles the mask is wide.
    pub columns: u32,
    /// How many tiles the mask is deep.
    pub rows: u32,
}

impl WaterMask {
    /// Uploads the mask of a region.
    #[must_use]
    pub fn new(device: &Device, queue: &wgpu::Queue, region: &WaterRegion) -> Self {
        let columns = region.columns.max(1);
        let rows = region.rows.max(1);
        let texture = device.create_texture(&TextureDescriptor {
            label: Some("water mask"),
            size: Extent3d {
                width: columns,
                height: rows,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TextureFormat::R8Unorm,
            usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: Some(TextureViewDimension::D2),
        });
        let view = texture.create_view(&TextureViewDescriptor::default());
        let mask = Self {
            texture,
            view,
            columns,
            rows,
        };
        mask.upload(queue, region);
        mask
    }

    /// Uploads a region into the mask, when the mask is the size of it.
    pub fn upload(&self, queue: &wgpu::Queue, region: &WaterRegion) {
        if region.columns != self.columns || region.rows != self.rows {
            return;
        }
        queue.write_texture(
            TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            &region.mask,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.columns),
                rows_per_image: Some(self.rows),
            },
            Extent3d {
                width: self.columns,
                height: self.rows,
                depth_or_array_layers: 1,
            },
        );
    }

    /// The view the pass binds.
    #[must_use]
    pub const fn view(&self) -> &TextureView {
        &self.view
    }
}

/// The key a pipeline is cached under.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct WaterKey {
    /// The formats the pipeline draws into, as their names: a texture
    /// format has no order of its own.
    formats: [String; 2],
}

/// The pass that shades the water of a frame.
pub struct WaterPass {
    device: Device,
    library: ShaderLibrary,
    cache: PipelineCache<WaterKey, RenderPipeline>,
    layout: BindGroupLayout,
    uniforms: Buffer,
}

impl WaterPass {
    /// Creates the pass and validates its shader.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader does not validate.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        library
            .update(WATER_SHADER_NAME, PASS_BODY, context.shader_caps())
            .map_err(|error| RenderError::Shader {
                name: error.name().to_owned(),
                message: error.message().to_owned(),
            })?;

        let device = context.device().clone();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(WATER_SHADER_NAME),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(WATER_UNIFORM_SIZE),
                    },
                    count: None,
                },
                Self::target_entry(1),
                Self::target_entry(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                Self::target_entry(4),
                Self::target_entry(5),
            ],
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water uniforms"),
            size: WATER_UNIFORM_SIZE,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            device,
            library,
            cache: PipelineCache::new(),
            layout,
            uniforms,
        })
    }

    /// One entry of the layout for a target of the G-buffer.
    fn target_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                // The values are read, not sampled: the texel of the pixel
                // is the one the pass wants, exactly.
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }
    }

    /// Shades the water of a frame, and submits the work.
    ///
    /// The lit target is read and the shaded colour is written to
    /// `lit_out`, which is another target of the same size: a pass cannot
    /// read and write one texture. The visibility target is written for
    /// every pixel of the picture.
    ///
    /// # Errors
    ///
    /// Returns an error when the pipeline cannot be built.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        context: &GpuContext,
        gbuffer: &GBuffer,
        lit: &LitTarget,
        lit_out: &LitTarget,
        visibility: &VisibilityTarget,
        mask: &WaterMask,
        camera: &ExtractedCamera,
        region: &WaterRegion,
        body: &ExtractedWaterBody,
        settings: &WaterSettings,
    ) -> Result<(), RenderError> {
        let pipeline = Self::pipeline(&self.device, &self.library, &self.layout, &mut self.cache)?;
        let uniforms = WaterUniforms::new(visibility.size(), camera, region, body, settings);
        context
            .queue()
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(WATER_SHADER_NAME),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        gbuffer.view(crate::gbuffer::GBufferTarget::Albedo),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(
                        gbuffer.view(crate::gbuffer::GBufferTarget::Depth),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        gbuffer.view(crate::gbuffer::GBufferTarget::Material),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(lit.view()),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(mask.view()),
                },
            ],
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(WATER_SHADER_NAME),
            });
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(WATER_SHADER_NAME),
                color_attachments: &[
                    Some(RenderPassColorAttachment {
                        view: lit_out.view(),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: LoadOp::Clear(Color::BLACK),
                            store: StoreOp::Store,
                        },
                    }),
                    Some(RenderPassColorAttachment {
                        view: visibility.view(),
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: LoadOp::Clear(Color::BLACK),
                            store: StoreOp::Store,
                        },
                    }),
                ],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        context.queue().submit([encoder.finish()]);
        Ok(())
    }

    /// The pipeline for the formats of the targets, built when needed.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader is missing or the pipeline cannot
    /// be built.
    fn pipeline<'p>(
        device: &Device,
        library: &ShaderLibrary,
        layout: &BindGroupLayout,
        cache: &'p mut PipelineCache<WaterKey, RenderPipeline>,
    ) -> Result<&'p RenderPipeline, RenderError> {
        let source = library
            .get(WATER_SHADER_NAME)
            .ok_or_else(|| RenderError::MissingShader {
                name: WATER_SHADER_NAME.to_owned(),
            })?
            .source();
        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(WATER_SHADER_NAME),
            source,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(WATER_SHADER_NAME),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        let key = WaterKey {
            formats: [
                format!("{:?}", crate::lighting::LIT_FORMAT),
                format!("{WATER_VISIBILITY_FORMAT:?}"),
            ],
        };
        let inputs = Inputs::empty()
            .with_bytes(PASS_BODY.as_bytes())
            .with_bytes(key.formats[0].as_bytes())
            .with_bytes(key.formats[1].as_bytes());

        cache
            .get_or_build(key, inputs, || -> Result<RenderPipeline, RenderError> {
                Ok(device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(WATER_SHADER_NAME),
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
                        targets: &[
                            Some(ColorTargetState {
                                format: crate::lighting::LIT_FORMAT,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            }),
                            Some(ColorTargetState {
                                format: WATER_VISIBILITY_FORMAT,
                                blend: None,
                                write_mask: wgpu::ColorWrites::ALL,
                            }),
                        ],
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

/// A whole number, as the float of the picture.
fn as_f32(value: i64) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    {
        value as f32
    }
}

/// A number of the wider kind, as the float of the picture.
fn units(value: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)]
    {
        value as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::mem::offset_of;

    use gf_cellgrid::color::Rgba8;
    use gf_core::fixed::Vec2Fx;
    use gf_world::projection::Projection25;

    /// A camera at the origin, at the ground, not zoomed.
    fn camera() -> ExtractedCamera {
        ExtractedCamera {
            position: Vec2Fx::ZERO,
            height: 0,
            zoom: 1.0,
            projection: Projection25::pitch_52(),
        }
    }

    /// A region of two by two tiles at the origin.
    fn region() -> WaterRegion {
        WaterRegion {
            origin: Vec2Fx::ZERO,
            columns: 2,
            rows: 2,
            mask: vec![255, 255, 255, 255],
        }
    }

    /// A body of water a quarter of a unit above the ground.
    fn body() -> ExtractedWaterBody {
        ExtractedWaterBody {
            identity: gf_core::ids::SimId::new(1),
            position: Vec2Fx::ZERO,
            level: 64,
            size: Vec2Fx::new(512, 512),
            tile_material: Some(2),
        }
    }

    #[test]
    fn the_uniform_is_a_whole_number_of_sixteen_bytes() {
        assert_eq!(WATER_UNIFORM_SIZE, 96);
        assert_eq!(
            std::mem::size_of::<WaterUniforms>(),
            usize::try_from(WATER_UNIFORM_SIZE).unwrap_or(0)
        );
    }

    #[test]
    fn the_offsets_are_where_the_shader_expects_them() {
        assert_eq!(offset_of!(WaterUniforms, size), 0);
        assert_eq!(offset_of!(WaterUniforms, camera), 8);
        assert_eq!(offset_of!(WaterUniforms, mask_origin), 16);
        assert_eq!(offset_of!(WaterUniforms, mask_size), 24);
        assert_eq!(offset_of!(WaterUniforms, water_colour), 32);
        assert_eq!(offset_of!(WaterUniforms, scale), 48);
        assert_eq!(offset_of!(WaterUniforms, k_depth), 52);
        assert_eq!(offset_of!(WaterUniforms, k_height), 56);
        assert_eq!(offset_of!(WaterUniforms, depth_a), 60);
        assert_eq!(offset_of!(WaterUniforms, depth_b), 64);
        assert_eq!(offset_of!(WaterUniforms, camera_height), 68);
        assert_eq!(offset_of!(WaterUniforms, level), 72);
        assert_eq!(offset_of!(WaterUniforms, absorption_k), 76);
        assert_eq!(offset_of!(WaterUniforms, visibility_k), 80);
        assert_eq!(offset_of!(WaterUniforms, exempt_material), 84);
        assert_eq!(offset_of!(WaterUniforms, exempt_factor), 88);
        assert_eq!(offset_of!(WaterUniforms, padding), 92);
    }

    #[test]
    fn the_uniform_carries_the_level_and_the_colour() {
        let settings = WaterSettings::pond();
        let mut camera = camera();
        camera.position = Vec2Fx::new(384, 512);
        camera.height = 128;
        let uniform = WaterUniforms::new(
            UVec2::new(1280, 720),
            &camera,
            &region(),
            &body(),
            &settings,
        );

        assert_eq!(uniform.size, [1280.0, 720.0]);
        // The place of the camera is in units, the way the projection says
        // it: a sub-unit count is not a place a pixel can be unprojected
        // from.
        assert_eq!(uniform.camera, [1.5, 2.0]);
        assert_eq!(uniform.camera_height, 0.5);
        assert_eq!(uniform.mask_origin, [0.0, 0.0]);
        assert_eq!(uniform.mask_size, [2.0, 2.0]);
        assert_eq!(uniform.level, 0.25);
        assert_eq!(uniform.absorption_k, 0.5);
        assert_eq!(uniform.visibility_k, 0.32);
        assert_eq!(uniform.exempt_material, 5);
        assert!((uniform.exempt_factor - 0.45).abs() < 1.0e-6);
        let linear = Rgba8::new(47, 163, 179, 255).to_linear();
        assert!((uniform.water_colour[0] - units(linear[0])).abs() < 1.0e-6);
        assert_eq!(uniform.water_colour[3], 0.0);
    }

    #[test]
    fn a_setting_of_no_exemption_has_the_sentinel() {
        let settings = WaterSettings::default();
        let uniform =
            WaterUniforms::new(UVec2::new(64, 64), &camera(), &region(), &body(), &settings);

        assert_eq!(uniform.exempt_material, NO_EXEMPT_MATERIAL);
        assert_eq!(uniform.exempt_factor, 1.0);
    }

    #[test]
    fn the_path_grows_with_the_drop_below_the_surface() {
        // The pitch-52 preset: the ray runs along (0.616, -0.788), so a
        // drop of a quarter of a unit is a path of about 0.317.
        let k_depth = Projection25::pitch_52().k_depth;
        let k_height = Projection25::pitch_52().k_height;

        let quarter = water_path(-0.25, 0.0, k_depth, k_height).expect("underwater");
        let half = water_path(-0.5, 0.0, k_depth, k_height).expect("underwater");
        assert!(quarter > 0.0, "the path is a length");
        assert!(half > quarter, "the deeper the longer");
        assert!((half - 2.0 * quarter).abs() < 1.0e-4, "it is proportional");
    }

    #[test]
    fn a_surface_at_or_above_the_level_is_not_underwater() {
        let k_depth = Projection25::pitch_52().k_depth;
        let k_height = Projection25::pitch_52().k_height;

        assert_eq!(water_path(0.0, 0.0, k_depth, k_height), None);
        assert_eq!(water_path(0.25, 0.0, k_depth, k_height), None);
        assert_eq!(water_path(-0.25, -0.5, k_depth, k_height), None);
    }

    #[test]
    fn a_projection_with_no_depth_on_the_screen_has_no_water() {
        let flat = Projection25 {
            pixels_per_unit: 6.0,
            k_depth: 0.0,
            k_height: 1.0,
            depth_a: 1.0,
            depth_b: 0.25,
        };

        assert_eq!(water_path(-0.25, 0.0, flat.k_depth, flat.k_height), None);
    }

    #[test]
    fn the_absorption_and_the_visibility_fall_with_the_path() {
        let (absorbed, visibility) = water_terms(0.0, 0.5, 0.32, 1.0);
        assert!((absorbed - 0.0).abs() < 1.0e-6);
        assert!((visibility - 1.0).abs() < 1.0e-6);

        let (absorbed, visibility) = water_terms(1.0, 0.5, 0.32, 1.0);
        assert!((absorbed - (1.0 - (-0.5_f32).exp())).abs() < 1.0e-6);
        assert!((visibility - (-0.32_f32).exp()).abs() < 1.0e-6);
        assert!(visibility < 1.0, "the visibility falls");
    }

    #[test]
    fn an_exempt_material_takes_a_fraction_of_the_absorption() {
        let (full, _) = water_terms(1.0, 0.5, 0.32, 1.0);
        let (exempt, _) = water_terms(1.0, 0.5, 0.32, 0.45);

        assert!(exempt < full, "the fish absorbs less");
        assert!((exempt - full * 0.45).abs() < 1.0e-6);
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
    fn the_water_shader_validates_without_a_device() {
        validate(WATER_SHADER_NAME, PASS_BODY, caps()).expect("the water shader is valid");
    }

    #[test]
    fn the_shader_and_the_cpu_agree_on_the_water_path() {
        // The shader's water_path is the CPU's water_path: the same
        // formula, so the two cannot drift.
        assert!(PASS_BODY.contains("let ray = length(vec2<f32>(u.k_depth, u.k_height));"));
        assert!(PASS_BODY.contains("(level - z) * ray / u.k_depth"));
    }

    #[test]
    fn the_shader_reads_the_visibility_back_to_the_glyphize() {
        assert!(PASS_BODY.contains("exp(-u.visibility_k * path)"));
        assert!(PASS_BODY.contains("out.visibility = vec2<f32>(1.0, 0.0)"));
    }
}
