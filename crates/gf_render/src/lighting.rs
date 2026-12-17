//! The lighting pass: the G-buffer lit, in one fullscreen draw.
//!
//! The scene pass writes what the world is made of — the colour of the
//! surfaces, the way they face, how far away they are — and this pass
//! turns that into light (docs/architecture.md 8.1, 8.3). It runs in
//! screen space, over the G-buffer, and it is the only pass that has to
//! know where in the world a pixel is: the depth and the place of the
//! pixel on the screen together say it, through the inverse of the
//! projection (docs/architecture.md 7.1, 8.3).
//!
//! The shading is the one the document gives: Lambert against the normal
//! of the surface, an ambient light, and point lights that reach so far
//! (docs/architecture.md 7.4). No PBR and no shadows — both are deferred
//! — and no emissive: the emissive target is not written yet, and the
//! glyphize is what reads it.
//!
//! The output is HDR, in `Rgba16Float`, the `lit` resource of section
//! 8.3. The lights are a **bounded list** in a storage buffer, in the
//! order of their identities, so the same frame is lit the same on every
//! machine.

use std::num::NonZeroU64;

use gf_core::fixed::SUB;
use gf_core::glam::UVec2;
use gf_gpu::{FrameTimer, GpuContext, Inputs, PipelineCache, ShaderLibrary};
use wgpu::{
    BindGroupLayout, BindingType, Buffer, BufferBindingType, BufferUsages, Color, ColorTargetState,
    Device, FragmentState, LoadOp, MultisampleState, PipelineCompilationOptions, PrimitiveState,
    RenderPassColorAttachment, RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor,
    ShaderModuleDescriptor, ShaderStages, StoreOp, Texture, TextureFormat, TextureUsages,
    TextureView, TextureViewDimension, VertexState,
};

use crate::error::RenderError;
use crate::extract::{ExtractedCamera, ExtractedLight};
use crate::gbuffer::GBuffer;
use gf_world::LightKind;

/// The format of the lit target: HDR colour, the way the lighting leaves
/// it. The shaders work in linear light, so the target is a float one.
pub const LIT_FORMAT: TextureFormat = TextureFormat::Rgba16Float;

/// How many point lights one frame can hold.
///
/// The bound is what keeps the loop of the shader bounded; a frame with
/// more lights than this lights the first ones of the order of their
/// identities, and says so once.
pub const MAX_LIGHTS: u32 = 32;

/// The name the lighting shader is known by.
pub const LIGHTING_SHADER_NAME: &str = "lighting";

/// The body of the pass.
const PASS_BODY: &str = include_str!("shaders/lighting.wgsl");

/// The uniforms of the pass: the picture, the camera, the projection, the
/// light of the world and the key light.
///
/// The layout is the one the shader reads, and the offsets are checked by
/// the tests, the way the layer uniforms are (docs/architecture.md 8.4).
/// The two ambients and the key are `vec4`s, so they sit on sixteen byte
/// edges; the scalars and `vec2`s, which are not, come between them and
/// after them.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct LightingUniforms {
    /// How many pixels the picture is, wide and tall.
    pub size: [f32; 2],
    /// Where the camera is on the ground, in units.
    pub camera: [f32; 2],
    /// How much a step forward is on the screen, compared with a step to
    /// the right.
    pub k_depth: f32,
    /// How much a step up is on the screen.
    pub k_height: f32,
    /// How much a step forward counts in the depth.
    pub depth_a: f32,
    /// How much a step up counts in the depth.
    pub depth_b: f32,
    /// The light of the world itself for a surface that faces up, in linear
    /// light, already as bright as it is.
    pub ambient: [f32; 4],
    /// The light of the world itself for a surface that faces down. The
    /// sky's when the scene has no ground colour, which is a flat ambient.
    pub ambient_ground: [f32; 4],
    /// How many pixels a unit of the world is, with the zoom.
    pub scale: f32,
    /// How high the camera is, in units.
    pub camera_height: f32,
    /// How many point lights the frame has.
    pub light_count: u32,
    /// Padding, so that the key light follows on a sixteen byte edge.
    pub padding: f32,
    /// The direction the key light comes from: x, y, z, and whether there
    /// is one at all in the fourth number.
    pub key_direction: [f32; 4],
    /// The key light: the colour in linear light, and how bright out of one.
    pub key_colour: [f32; 4],
}

/// A point light, as the GPU lights with it.
///
/// The layout is two `vec4`s, because that is what the shader reads: a
/// `vec4` is sixteen bytes on both sides, and there is no padding for the
/// two of them to disagree about.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GpuLight {
    /// Where it is: the x, the forward y, the height, and how far it
    /// reaches — all in units.
    pub place: [f32; 4],
    /// What it is: the colour in linear light, and how bright out of one.
    pub tint: [f32; 4],
}

/// The key a pipeline is cached under.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct LightingKey {
    /// The format the pipeline draws into, as its name: a texture format
    /// has no order of its own.
    format: String,
}

/// The lit target: the HDR colour the lighting leaves.
///
/// It is the `lit` resource of section 8.3, and it is a resource of its
/// own rather than a fifth target of the G-buffer, because the glyphize
/// reads it and the effects come after it.
pub struct LitTarget {
    texture: Texture,
    view: TextureView,
    size: UVec2,
}

impl LitTarget {
    /// Creates the target of a picture.
    #[must_use]
    pub fn new(device: &Device, size: UVec2) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lit"),
            size: wgpu::Extent3d {
                width: size.x,
                height: size.y,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LIT_FORMAT,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::COPY_SRC
                | TextureUsages::COPY_DST
                | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
            texture_binding_view_dimension: Some(TextureViewDimension::D2),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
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

    /// The texture, for the readback and the debug view.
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

/// The pass that lights the G-buffer.
///
/// The shader is validated when the pass is made, and the pipeline is
/// built the first time a format is drawn into and kept for the next time
/// (docs/architecture.md 8.9).
pub struct LightingPass {
    device: Device,
    library: ShaderLibrary,
    cache: PipelineCache<LightingKey, RenderPipeline>,
    layout: BindGroupLayout,
    uniforms: Buffer,
    lights: Buffer,
    warned: bool,
    warned_key: bool,
}

impl LightingPass {
    /// Creates the pass and validates its shader.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader does not validate.
    pub fn new(context: &GpuContext) -> Result<Self, RenderError> {
        let mut library = ShaderLibrary::new();
        library
            .update(LIGHTING_SHADER_NAME, PASS_BODY, context.shader_caps())
            .map_err(|error| RenderError::Shader {
                name: error.name().to_owned(),
                message: error.message().to_owned(),
            })?;

        let device = context.device().clone();
        let layout = Self::layout(&device);
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lighting uniforms"),
            size: u64::try_from(std::mem::size_of::<LightingUniforms>()).unwrap_or(64),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lighting lights"),
            size: u64::from(MAX_LIGHTS)
                * u64::try_from(std::mem::size_of::<GpuLight>()).unwrap_or(32),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Ok(Self {
            device,
            library,
            cache: PipelineCache::new(),
            layout,
            uniforms,
            lights,
            warned: false,
            warned_key: false,
        })
    }

    /// The layout of the pass: the uniforms, the four targets of the
    /// G-buffer it reads (the colour, the way the surface faces, the depth
    /// and the shadow), and the lights.
    fn layout(device: &Device) -> BindGroupLayout {
        device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(LIGHTING_SHADER_NAME),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            u64::try_from(std::mem::size_of::<LightingUniforms>()).unwrap_or(64),
                        ),
                    },
                    count: None,
                },
                Self::target_entry(1),
                Self::target_entry(2),
                Self::target_entry(3),
                Self::target_entry(5),
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: NonZeroU64::new(
                            u64::try_from(std::mem::size_of::<GpuLight>()).unwrap_or(32),
                        ),
                    },
                    count: None,
                },
            ],
        })
    }

    /// One entry of the layout for a target of the G-buffer.
    fn target_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
        wgpu::BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                // The values are read, not sampled: the texel of the pixel
                // is the one the lighting wants, exactly.
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }
    }

    /// Lights the G-buffer into the lit target, and submits the work.
    ///
    /// A projection that has no inverse is not lit: the pass says so once
    /// and leaves the target cleared, rather than lighting with a place
    /// that is not a place (docs/architecture.md 8.9).
    ///
    /// # Errors
    ///
    /// Returns an error when the pipeline cannot be built.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub fn draw(
        &mut self,
        context: &GpuContext,
        gbuffer: &GBuffer,
        lit: &LitTarget,
        camera: &ExtractedCamera,
        lights: &[ExtractedLight],
        timer: Option<&FrameTimer>,
        part: u32,
    ) -> Result<(), RenderError> {
        let pipeline = Self::pipeline(&self.device, &self.library, &self.layout, &mut self.cache)?;

        let keys = lights
            .iter()
            .filter(|light| light.kind == LightKind::Directional)
            .count();
        if keys > 1 && !self.warned_key {
            tracing::warn!(
                keys,
                "the frame has more than one key light; the first in the order of their identities is used"
            );
            self.warned_key = true;
        }

        let mut frame = gpu_lights(lights);
        let held = usize::try_from(MAX_LIGHTS).unwrap_or(usize::MAX);
        if frame.lights.len() > held {
            if !self.warned {
                tracing::warn!(
                    lights = frame.lights.len(),
                    max = MAX_LIGHTS,
                    "the frame has more lights than the pass holds; the last ones are not lit"
                );
                self.warned = true;
            }
            frame.lights.truncate(held);
        }

        let key_direction = frame.key.map_or([0.0_f32; 4], |key| {
            [key.direction[0], key.direction[1], key.direction[2], 1.0]
        });
        let uniforms = LightingUniforms {
            size: [pixels(lit.size.x), pixels(lit.size.y)],
            camera: [units(camera.position.x), units(camera.position.y)],
            k_depth: camera.projection.k_depth,
            k_height: camera.projection.k_height,
            depth_a: camera.projection.depth_a,
            depth_b: camera.projection.depth_b,
            ambient: frame.ambient,
            ambient_ground: frame.ambient_ground,
            scale: camera.projection.scale(camera.zoom),
            camera_height: units(camera.height),
            light_count: u32::try_from(frame.lights.len()).unwrap_or(u32::MAX),
            padding: 0.0,
            key_direction,
            key_colour: frame.key.map_or([0.0_f32; 4], |key| key.colour),
        };
        context
            .queue()
            .write_buffer(&self.uniforms, 0, bytemuck::bytes_of(&uniforms));

        let bytes = bytemuck::cast_slice(frame.lights.as_slice());
        context.queue().write_buffer(&self.lights, 0, bytes);

        let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(LIGHTING_SHADER_NAME),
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
                        gbuffer.view(crate::gbuffer::GBufferTarget::Normal),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(
                        gbuffer.view(crate::gbuffer::GBufferTarget::Depth),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.lights.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(
                        gbuffer.view(crate::gbuffer::GBufferTarget::Shadow),
                    ),
                },
            ],
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some(LIGHTING_SHADER_NAME),
            });
        {
            let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
                label: Some(LIGHTING_SHADER_NAME),
                color_attachments: &[Some(RenderPassColorAttachment {
                    view: lit.view(),
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: LoadOp::Clear(Color::BLACK),
                        store: StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: timer.and_then(|timer| timer.writes(part)),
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

    /// The pipeline for the format of the lit target, built when needed.
    ///
    /// The parts of the pass are handed over one by one, so that the draw
    /// that asks for the pipeline can use the other parts of the pass
    /// while the pipeline is out of the cache.
    ///
    /// # Errors
    ///
    /// Returns an error when the shader is missing or the pipeline cannot
    /// be built.
    fn pipeline<'p>(
        device: &Device,
        library: &ShaderLibrary,
        layout: &BindGroupLayout,
        cache: &'p mut PipelineCache<LightingKey, RenderPipeline>,
    ) -> Result<&'p RenderPipeline, RenderError> {
        let source = library
            .get(LIGHTING_SHADER_NAME)
            .ok_or_else(|| RenderError::MissingShader {
                name: LIGHTING_SHADER_NAME.to_owned(),
            })?
            .source();

        let module = device.create_shader_module(ShaderModuleDescriptor {
            label: Some(LIGHTING_SHADER_NAME),
            source,
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(LIGHTING_SHADER_NAME),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });

        let key = LightingKey {
            format: format!("{LIT_FORMAT:?}"),
        };
        let inputs = Inputs::empty()
            .with_bytes(PASS_BODY.as_bytes())
            .with_bytes(key.format.as_bytes());

        cache
            .get_or_build(key, inputs, || -> Result<RenderPipeline, RenderError> {
                Ok(device.create_render_pipeline(&RenderPipelineDescriptor {
                    label: Some(LIGHTING_SHADER_NAME),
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

/// The lights of a frame, as the GPU lights with them.
///
/// The ambient lights have no place, so they are summed into the two terms
/// of the world's light — the order of the identities is the order they are
/// handed over in, so the sum is the same on every machine — and the point
/// lights become the list of the shader. The first directional light of the
/// order becomes the key; a second one is left out, the way the water pass
/// leaves out a second body of water. A light that is none of the three
/// kinds is left out.
#[must_use]
pub fn gpu_lights(lights: &[ExtractedLight]) -> FrameLights {
    let mut ambient = [0.0_f32; 4];
    let mut ground = [0.0_f32; 4];
    let mut any_ground = false;
    let mut points = Vec::new();
    let mut key = None;
    for light in lights {
        match light.kind {
            LightKind::Ambient => {
                let colour = light.colour.to_linear();
                let brightness = f32::from(light.intensity) / 255.0;
                ambient[0] += as_f32(colour[0]) * brightness;
                ambient[1] += as_f32(colour[1]) * brightness;
                ambient[2] += as_f32(colour[2]) * brightness;
                // An ambient light that says no ground colour is flat: it
                // adds nothing to the ground term.
                if let Some(colour) = light.ground_colour {
                    let below = colour.to_linear();
                    ground[0] += as_f32(below[0]) * brightness;
                    ground[1] += as_f32(below[1]) * brightness;
                    ground[2] += as_f32(below[2]) * brightness;
                    any_ground = true;
                }
            }
            LightKind::Point => {
                let colour = light.colour.to_linear();
                points.push(GpuLight {
                    place: [
                        units(light.position.x),
                        units(light.position.y),
                        units(light.height),
                        units(light.radius),
                    ],
                    tint: [
                        as_f32(colour[0]),
                        as_f32(colour[1]),
                        as_f32(colour[2]),
                        f32::from(light.intensity) / 255.0,
                    ],
                });
            }
            LightKind::Directional => {
                if key.is_none() {
                    let colour = light.colour.to_linear();
                    key = Some(KeyLight {
                        direction: light.orientation.sun_direction(),
                        colour: [
                            as_f32(colour[0]),
                            as_f32(colour[1]),
                            as_f32(colour[2]),
                            f32::from(light.intensity) / 255.0,
                        ],
                    });
                }
            }
        }
    }
    // A scene that says no ground colour is the flat ambient of the older
    // engine: the ground term is the sky's.
    if !any_ground {
        ground = ambient;
    }
    FrameLights {
        lights: points,
        ambient,
        ambient_ground: ground,
        key,
    }
}

/// The lights of one frame, ready for the pass.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameLights {
    /// The point lights, in the order of their identities.
    pub lights: Vec<GpuLight>,
    /// The light of the world itself for a surface that faces up, in linear
    /// light.
    pub ambient: [f32; 4],
    /// The light of the world itself for a surface that faces down; the
    /// sky's when the scene has no ground colour, which is a flat ambient.
    pub ambient_ground: [f32; 4],
    /// The key light of the frame, when the scene has one.
    pub key: Option<KeyLight>,
}

/// The key light of a frame: where it comes from, and what it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KeyLight {
    /// The direction the light comes from, a unit vector: x to the right, y
    /// forward and z up. The light travels the other way.
    pub direction: [f32; 3],
    /// What it is: the colour in linear light, and how bright out of one.
    pub colour: [f32; 4],
}

/// The colour a surface is lit with, from the parts of it.
///
/// The CPU side of the shader, so a device test can hold the two
/// together: the same formula, the same order, the same numbers
/// (docs/architecture.md 8.9).
#[must_use]
pub fn shade(albedo: [f32; 3], normal: [f32; 3], world: [f32; 3], frame: &FrameLights) -> [f32; 3] {
    // The two-tone ambient of the world: a surface that faces up takes the
    // sky's light, and one that faces down takes the ground's.
    let facing = (normal[2] * 0.5 + 0.5).clamp(0.0, 1.0);
    let mut light = mix(frame.ambient_ground, frame.ambient, facing);
    if let Some(key) = frame.key {
        let lambert = dot(normal, key.direction).max(0.0);
        light[0] += key.colour[0] * key.colour[3] * lambert;
        light[1] += key.colour[1] * key.colour[3] * lambert;
        light[2] += key.colour[2] * key.colour[3] * lambert;
    }
    for lamp in &frame.lights {
        let to_light = [
            lamp.place[0] - world[0],
            lamp.place[1] - world[1],
            lamp.place[2] - world[2],
        ];
        let distance = length(to_light);
        let direction = scale(to_light, 1.0 / distance.max(1.0e-6));
        let lambert = dot(normal, direction).max(0.0);
        let reached = falloff(distance, lamp.place[3]) * lamp.tint[3] * lambert;
        light[0] += lamp.tint[0] * reached;
        light[1] += lamp.tint[1] * reached;
        light[2] += lamp.tint[2] * reached;
    }
    [
        albedo[0] * light[0],
        albedo[1] * light[1],
        albedo[2] * light[2],
    ]
}

/// One colour, so much of the way from the first to the second.
fn mix(from: [f32; 4], to: [f32; 4], t: f32) -> [f32; 4] {
    let mut out = [0.0_f32; 4];
    for (index, value) in out.iter_mut().enumerate() {
        *value = from[index] * (1.0 - t) + to[index] * t;
    }
    out
}

/// How much of a light reaches a place, out of one.
///
/// The falloff is smooth, and it is nothing at the radius and beyond.
#[must_use]
pub fn falloff(distance: f32, radius: f32) -> f32 {
    let t = (1.0 - distance / radius.max(1.0e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The length of a vector.
fn length(vector: [f32; 3]) -> f32 {
    dot(vector, vector).sqrt()
}

/// The scalar product of two vectors.
fn dot(one: [f32; 3], other: [f32; 3]) -> f32 {
    one[0] * other[0] + one[1] * other[1] + one[2] * other[2]
}

/// A vector, so many times itself.
fn scale(vector: [f32; 3], factor: f32) -> [f32; 3] {
    [vector[0] * factor, vector[1] * factor, vector[2] * factor]
}

/// A sub-unit count as the units of the world.
fn units(value: i32) -> f32 {
    as_f32(f64::from(value) / f64::from(SUB))
}

/// A count of pixels as the float of the picture.
fn pixels(value: u32) -> f32 {
    as_f32(f64::from(value))
}

/// A float of the wider kind, as the float of the picture.
fn as_f32(value: f64) -> f32 {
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
    use gf_core::ids::SimId;

    /// A light as the extract hands it over.
    fn extracted(
        id: u64,
        kind: LightKind,
        x: i32,
        y: i32,
        height: i32,
        colour: Rgba8,
    ) -> ExtractedLight {
        ExtractedLight {
            identity: SimId::new(id),
            kind,
            position: Vec2Fx::new(x, y),
            height,
            radius: 256,
            intensity: 200,
            colour,
            orientation: gf_world::Orientation25::default(),
            ground_colour: None,
        }
    }

    /// A key light as the extract hands it over.
    fn key_light(id: u64, yaw: f32, pitch: f32, colour: Rgba8) -> ExtractedLight {
        let mut light = extracted(id, LightKind::Directional, 0, 0, 0, colour);
        light.orientation = gf_world::Orientation25::from_degrees(yaw, pitch);
        light.intensity = 255;
        light
    }

    /// The lights of a frame with nothing in it.
    fn empty_frame() -> FrameLights {
        FrameLights::default()
    }

    #[test]
    fn the_uniforms_are_a_whole_number_of_sixteen_bytes() {
        assert_eq!(size_of::<LightingUniforms>() % 16, 0);
        assert_eq!(size_of::<LightingUniforms>(), 112);
    }

    #[test]
    fn the_offsets_are_where_the_shader_expects_them() {
        assert_eq!(offset_of!(LightingUniforms, size), 0);
        assert_eq!(offset_of!(LightingUniforms, camera), 8);
        assert_eq!(offset_of!(LightingUniforms, k_depth), 16);
        assert_eq!(offset_of!(LightingUniforms, k_height), 20);
        assert_eq!(offset_of!(LightingUniforms, depth_a), 24);
        assert_eq!(offset_of!(LightingUniforms, depth_b), 28);
        assert_eq!(offset_of!(LightingUniforms, ambient), 32);
        assert_eq!(offset_of!(LightingUniforms, ambient_ground), 48);
        assert_eq!(offset_of!(LightingUniforms, scale), 64);
        assert_eq!(offset_of!(LightingUniforms, camera_height), 68);
        assert_eq!(offset_of!(LightingUniforms, light_count), 72);
        assert_eq!(offset_of!(LightingUniforms, padding), 76);
        assert_eq!(offset_of!(LightingUniforms, key_direction), 80);
        assert_eq!(offset_of!(LightingUniforms, key_colour), 96);
    }

    #[test]
    fn a_light_is_two_vec4s() {
        assert_eq!(size_of::<GpuLight>(), 32);
        assert_eq!(offset_of!(GpuLight, tint), 16);
    }

    #[test]
    fn the_ambient_lights_are_summed_in_the_order_of_their_identities() {
        let lights = [
            extracted(2, LightKind::Ambient, 0, 0, 0, Rgba8::new(255, 0, 0, 255)),
            extracted(1, LightKind::Ambient, 0, 0, 0, Rgba8::new(0, 0, 255, 255)),
        ];
        let frame = gpu_lights(&lights);
        assert!(frame.lights.is_empty(), "the ambient lights have no place");

        let red = 1.0 * 200.0 / 255.0;
        let blue = 1.0 * 200.0 / 255.0;
        assert!((frame.ambient[0] - red).abs() < 1.0e-5);
        assert!(frame.ambient[1].abs() < 1.0e-6);
        assert!((frame.ambient[2] - blue).abs() < 1.0e-5);
        // Neither of them says a ground colour, so the ambient is flat.
        assert_eq!(frame.ambient_ground, frame.ambient);
        assert!(frame.key.is_none());
    }

    #[test]
    fn an_ambient_light_with_a_ground_colour_lights_the_two_tones() {
        let mut light = extracted(
            1,
            LightKind::Ambient,
            0,
            0,
            0,
            Rgba8::new(255, 255, 255, 255),
        );
        light.ground_colour = Some(Rgba8::new(0, 0, 0, 255));
        light.intensity = 255;

        let frame = gpu_lights(&[light]);

        assert!(frame.ambient[0] > 0.99, "the sky is white");
        assert!(frame.ambient_ground[0] < 1.0e-6, "the ground is black");
    }

    #[test]
    fn the_first_key_light_of_the_order_is_the_one_that_is_used() {
        let lights = [
            key_light(2, 0.0, 0.0, Rgba8::new(255, 0, 0, 255)),
            key_light(1, 90.0, 0.0, Rgba8::new(0, 0, 255, 255)),
        ];
        let frame = gpu_lights(&lights);

        let key = frame.key.expect("the key light is there");
        // The identity 2 comes first in the order the extract hands over.
        assert!((key.direction[0]).abs() < 1.0e-6);
        assert!((key.direction[1] - 1.0).abs() < 1.0e-6, "yaw 0 is ahead");
        assert!(key.colour[0] > 0.99 && key.colour[1].abs() < 1.0e-6);
        assert!((key.colour[3] - 1.0).abs() < 1.0e-6, "the intensity is 255");
    }

    #[test]
    fn a_key_light_without_an_orientation_faces_ahead() {
        let frame = gpu_lights(&[extracted(1, LightKind::Directional, 0, 0, 0, Rgba8::WHITE)]);
        let key = frame.key.expect("the key light is there");
        assert!((key.direction[1] - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn a_point_light_becomes_two_vec4s_in_units() {
        let lights = [extracted(
            1,
            LightKind::Point,
            256,
            -512,
            128,
            Rgba8::new(255, 128, 0, 255),
        )];
        let frame = gpu_lights(&lights);
        assert_eq!(frame.lights.len(), 1);
        let lamp = frame.lights[0];
        assert_eq!(lamp.place, [1.0, -2.0, 0.5, 1.0]);
        assert_eq!(lamp.tint[3], 200.0 / 255.0);
        let linear = Rgba8::new(255, 128, 0, 255).to_linear();
        assert!((lamp.tint[0] - as_f32(linear[0])).abs() < 1.0e-6);
        assert!((lamp.tint[1] - as_f32(linear[1])).abs() < 1.0e-6);
        assert!((lamp.tint[2] - as_f32(linear[2])).abs() < 1.0e-6);
    }

    #[test]
    fn a_surface_is_lit_by_the_ambient_light_alone() {
        let albedo = [0.5, 0.25, 0.125];
        let mut frame = empty_frame();
        frame.ambient = [0.2, 0.2, 0.2, 0.0];
        frame.ambient_ground = frame.ambient;
        let lit = shade(albedo, [0.0, 0.0, 1.0], [0.0, 0.0, 0.0], &frame);
        assert!((lit[0] - 0.1).abs() < 1.0e-6);
        assert!((lit[1] - 0.05).abs() < 1.0e-6);
        assert!((lit[2] - 0.025).abs() < 1.0e-6);
    }

    #[test]
    fn a_surface_that_faces_down_takes_the_light_of_the_ground() {
        let albedo = [1.0, 1.0, 1.0];
        let mut frame = empty_frame();
        frame.ambient = [1.0, 0.0, 0.0, 0.0];
        frame.ambient_ground = [0.0, 0.0, 1.0, 0.0];

        // Up: the sky's red. Down: the ground's blue. Sideways: half of
        // each, the way the mockup mixes the two tones.
        let up = shade(albedo, [0.0, 0.0, 1.0], [0.0, 0.0, 0.0], &frame);
        assert!(up[0] > 0.99 && up[2].abs() < 1.0e-6);
        let down = shade(albedo, [0.0, 0.0, -1.0], [0.0, 0.0, 0.0], &frame);
        assert!(down[2] > 0.99 && down[0].abs() < 1.0e-6);
        let side = shade(albedo, [1.0, 0.0, 0.0], [0.0, 0.0, 0.0], &frame);
        assert!((side[0] - 0.5).abs() < 1.0e-6 && (side[2] - 0.5).abs() < 1.0e-6);
    }

    #[test]
    fn the_key_light_lights_a_surface_that_faces_it() {
        let albedo = [1.0, 1.0, 1.0];
        let mut frame = empty_frame();
        frame.key = Some(KeyLight {
            direction: [0.0, 0.0, 1.0],
            colour: [1.0, 1.0, 1.0, 1.0],
        });

        // Overhead, so a surface that faces up is fully lit.
        let up = shade(albedo, [0.0, 0.0, 1.0], [0.0, 0.0, 0.0], &frame);
        assert!(up[0] > 0.99, "the key is overhead: {}", up[0]);
        // Facing away: nothing.
        let back = shade(albedo, [0.0, 0.0, -1.0], [0.0, 0.0, 0.0], &frame);
        assert!(back[0].abs() < 1.0e-6, "facing away: {}", back[0]);
        // A surface that faces the light at forty-five degrees takes half.
        let half = shade(
            albedo,
            [
                0.0,
                std::f32::consts::FRAC_1_SQRT_2,
                std::f32::consts::FRAC_1_SQRT_2,
            ],
            [0.0, 0.0, 0.0],
            &frame,
        );
        assert!(
            (half[0] - std::f32::consts::FRAC_1_SQRT_2).abs() < 1.0e-6,
            "the Lambert term is the cosine: {}",
            half[0]
        );
    }

    #[test]
    fn a_light_reaches_the_surface_it_is_over_and_not_the_one_it_is_not() {
        let albedo = [1.0, 1.0, 1.0];
        let lamp = GpuLight {
            place: [0.0, 0.0, 1.0, 10.0],
            tint: [1.0, 1.0, 1.0, 1.0],
        };
        let mut frame = empty_frame();
        frame.lights = vec![lamp];

        // Straight under the light, and facing up: fully lit.
        let under = shade(albedo, [0.0, 0.0, 1.0], [0.0, 0.0, 0.0], &frame);
        assert!(under[0] > 0.9, "the light is straight above: {}", under[0]);

        // A hundred units away, when the light reaches ten: nothing.
        let far = shade(albedo, [0.0, 0.0, 1.0], [100.0, 0.0, 0.0], &frame);
        assert!(far[0] < 1.0e-6, "out of reach: {}", far[0]);

        // Facing away from the light: nothing.
        let back = shade(albedo, [0.0, 0.0, -1.0], [0.0, 0.0, 0.0], &frame);
        assert!(back[0] < 1.0e-6, "facing away: {}", back[0]);
    }

    #[test]
    fn the_falloff_is_smooth_and_stops_at_the_radius() {
        assert!(falloff(0.0, 10.0) > 0.99);
        assert!(falloff(5.0, 10.0) > 0.4 && falloff(5.0, 10.0) < 0.6);
        assert_eq!(falloff(10.0, 10.0), 0.0);
        assert_eq!(falloff(20.0, 10.0), 0.0);
    }
}
